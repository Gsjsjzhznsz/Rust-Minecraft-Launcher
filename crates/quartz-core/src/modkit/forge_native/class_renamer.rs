//! 纯 Rust JVM `.class` 字节码重命名器（等价 `ForgeAutoRenamingTool` / `AutoRenamingTool`）：
//! 完整实现 ASM 9 `ClassWriter(classReader, 0)` 追加式常量池与访问序语义，
//! 以及 `--ann-fix`、`--ids-fix`、`--src-fix`、`--record-fix` 全部转换规则：
//! - 常量池 `#1..#(N-1)` 与原始 `BootstrapMethods` 表 `#0..#(M-1)` 保持原样，所有新/映射符号按 ASM `ClassReader.accept()` 顺序去重追加
//! - 完整重写类头、属性（InnerClasses/EnclosingMethod/Signature/SourceFile/Annotations/NestHost/NestMembers/PermittedSubclasses/Record）、
//!   字段、方法、Code 字节码指令（含 ldc/ldc_w 宽化、Fieldref/Methodref/InterfaceMethodref/Class/InvokeDynamic）、
//!   TryCatchBlock、StackMapTable (`ITEM_Object`)、LocalVariableTable/LocalVariableTypeTable（含 TSRG2 参数名映射）
//! 全程零 JVM / 零 JIT，可直接在任意平台（含无 JIT 的 iOS / Android）运行。

use crate::error::{Error, Result};
use crate::modkit::forge_native::jarsplitter::forge_fixed_datetime;
use crate::modkit::forge_native::mappings::MappingSet;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::io::{Read, Write};
use std::path::Path;
use zip::write::SimpleFileOptions;
use zip::CompressionMethod;

#[derive(Debug, Clone, Default)]
pub struct RenameReport {
    pub total_classes: usize,
    pub renamed_classes: usize,
    pub remapped_members: usize,
}

/// 类继承图（obf_class -> [super_class, interfaces...]），用于查找父类/接口的字段与方法映射。
#[derive(Debug, Default)]
struct ClassHierarchy {
    /// super_class (Option) + interfaces (Vec)
    super_class: HashMap<String, String>,
    interfaces: HashMap<String, Vec<String>>,
    parents: HashMap<String, Vec<String>>,
    /// 每个类的访问标志（用于判断是否为接口等）
    access: HashMap<String, u16>,
}

impl ClassHierarchy {
    /// JVMS §5.4.3.2 字段解析顺序：本类 -> 直接/间接超接口 -> 父类（递归）。
    fn resolve_field<'a>(
        &self,
        mappings: &'a MappingSet,
        owner: &str,
        name: &str,
    ) -> Option<&'a str> {
        fn dfs<'a>(
            h: &ClassHierarchy,
            mappings: &'a MappingSet,
            cur: &str,
            name: &str,
            visited: &mut HashSet<String>,
        ) -> Option<&'a str> {
            if !visited.insert(cur.to_string()) {
                return None;
            }
            if let Some(mapped) = mappings.fields.get(cur).and_then(|m| m.get(name)) {
                return Some(mapped.as_str());
            }
            if let Some(ifcs) = h.interfaces.get(cur) {
                for ifc in ifcs {
                    if let Some(found) = dfs(h, mappings, ifc, name, visited) {
                        return Some(found);
                    }
                }
            }
            if let Some(sc) = h.super_class.get(cur) {
                if let Some(found) = dfs(h, mappings, sc, name, visited) {
                    return Some(found);
                }
            }
            None
        }
        let mut visited = HashSet::new();
        dfs(self, mappings, owner, name, &mut visited)
    }

    fn resolve_method<'a>(
        &self,
        mappings: &'a MappingSet,
        owner: &str,
        name: &str,
        desc: &str,
    ) -> Option<&'a str> {
        if name == "<init>" || name == "<clinit>" {
            return None;
        }
        let mut queue = VecDeque::new();
        let mut visited = HashSet::new();
        queue.push_back(owner);
        visited.insert(owner);
        while let Some(cur) = queue.pop_front() {
            if let Some(mapped) = mappings
                .methods
                .get(cur)
                .and_then(|m| m.get(&(name.to_string(), desc.to_string())))
            {
                return Some(mapped.as_str());
            }
            if let Some(ps) = self.parents.get(cur) {
                for p in ps {
                    if visited.insert(p.as_str()) {
                        queue.push_back(p.as_str());
                    }
                }
            }
        }
        None
    }

    fn resolve_params<'a>(
        &self,
        mappings: &'a MappingSet,
        owner: &str,
        name: &str,
        desc: &str,
    ) -> Option<&'a [(u32, String, String)]> {
        let mut queue = VecDeque::new();
        let mut visited = HashSet::new();
        queue.push_back(owner);
        visited.insert(owner);
        while let Some(cur) = queue.pop_front() {
            if let Some(plist) = mappings
                .params
                .get(cur)
                .and_then(|m| m.get(&(name.to_string(), desc.to_string())))
            {
                return Some(plist.as_slice());
            }
            if let Some(ps) = self.parents.get(cur) {
                for p in ps {
                    if visited.insert(p.as_str()) {
                        queue.push_back(p.as_str());
                    }
                }
            }
        }
        None
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct RenameOptions {
    pub src_fix: bool,
    pub fresh_cp: bool,
    pub asm6_mode: bool,
    pub strip_sigs: bool,
}

/// 等价 `AutoRenamingTool --input <slim> --output <srg> --names <mappings> --ann-fix --ids-fix --src-fix --record-fix`。
pub fn rename_jar(
    input_jar: &Path,
    output_jar: &Path,
    mappings: &MappingSet,
    src_fix: bool,
) -> Result<RenameReport> {
    rename_jar_with_options(
        input_jar,
        output_jar,
        mappings,
        RenameOptions {
            src_fix,
            fresh_cp: false,
            asm6_mode: false,
            strip_sigs: false,
        },
    )
}

/// 支持两种常量池模式：`fresh_cp = false`（ASM 9 `ClassWriter(cr, 0)`，用于 Forge/NeoForge 1.17+ AutoRenamingTool），
/// `fresh_cp = true`（ASM 6.1.1 `ClassWriter(0)` 从零构建常量池，用于 Forge 1.13–1.16.5 SpecialSource）。
pub fn rename_jar_with_mode(
    input_jar: &Path,
    output_jar: &Path,
    mappings: &MappingSet,
    src_fix: bool,
    fresh_cp: bool,
) -> Result<RenameReport> {
    rename_jar_with_options(
        input_jar,
        output_jar,
        mappings,
        RenameOptions {
            src_fix,
            fresh_cp,
            asm6_mode: fresh_cp,
            strip_sigs: false,
        },
    )
}

pub fn rename_jar_with_options(
    input_jar: &Path,
    output_jar: &Path,
    mappings: &MappingSet,
    rename_opts: RenameOptions,
) -> Result<RenameReport> {
    let src_fix = rename_opts.src_fix;
    let fresh_cp = rename_opts.fresh_cp;
    let asm6_mode = rename_opts.asm6_mode;
    let strip_sigs = rename_opts.strip_sigs;
    let infile = std::fs::File::open(input_jar)
        .map_err(|e| Error::Other(format!("class_renamer 无法打开 {}: {e}", input_jar.display())))?;
    let mut zin = zip::ZipArchive::new(infile)?;

    // 1. 预读全部条目并构建继承图
    let mut entries: Vec<(String, Vec<u8>)> = Vec::with_capacity(zin.len());
    let mut hierarchy = ClassHierarchy::default();

    for i in 0..zin.len() {
        let mut entry = zin.by_index(i)?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().to_string();
        let mut bytes = Vec::with_capacity(entry.size() as usize);
        entry.read_to_end(&mut bytes)?;
        if name.ends_with(".class") {
            if let Ok((this_cls, access, super_cls, ifcs)) = parse_class_header(&bytes) {
                let mut parents = Vec::with_capacity(ifcs.len() + 1);
                if let Some(sc) = super_cls {
                    parents.push(sc.clone());
                    hierarchy.super_class.insert(this_cls.clone(), sc);
                }
                parents.extend(ifcs.iter().cloned());
                hierarchy.interfaces.insert(this_cls.clone(), ifcs);
                hierarchy.access.insert(this_cls.clone(), access);
                hierarchy.parents.insert(this_cls, parents);
            }
        }
        entries.push((name, bytes));
    }

    if let Some(p) = output_jar.parent() {
        std::fs::create_dir_all(p)?;
    }
    let mut zout = zip::ZipWriter::new(std::fs::File::create(output_jar)?);
    let opts = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .last_modified_time(forge_fixed_datetime());

    let mut report = RenameReport::default();

    // 2. 逐类重命名并写出
    for (name, bytes) in entries {
        if let Some(stem) = name.strip_suffix(".class") {
            report.total_classes += 1;
            let mapped_name = mappings.map_class(stem);
            if mapped_name != stem {
                report.renamed_classes += 1;
            }
            let (new_bytes, remapped) =
                remap_class_bytes(&bytes, mappings, &hierarchy, src_fix, fresh_cp, asm6_mode)?;
            report.remapped_members += remapped;
            let out_name = format!("{mapped_name}.class");
            zout.start_file(&out_name, opts)?;
            zout.write_all(&new_bytes)?;
        } else {
            if strip_sigs && crate::modkit::forge_native::binpatch::is_jar_signature_file(&name) {
                continue;
            }
            zout.start_file(&name, opts)?;
            if strip_sigs && name.eq_ignore_ascii_case("META-INF/MANIFEST.MF") {
                let stripped = crate::modkit::forge_native::binpatch::strip_manifest_digests(&bytes);
                zout.write_all(&stripped)?;
            } else {
                zout.write_all(&bytes)?;
            }
        }
    }

    zout.finish()?;
    Ok(report)
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum CpEntry {
    Empty,
    Utf8(String),
    Int(u32),
    Float(u32),
    Long(u64),
    Double(u64),
    Class(u16),
    String(u16),
    Fieldref(u16, u16),
    Methodref(u16, u16),
    InterfaceMethodref(u16, u16),
    NameAndType(u16, u16),
    MethodHandle(u8, u16),
    MethodType(u16),
    Dynamic(u16, u16),
    InvokeDynamic(u16, u16),
    Module(u16),
    Package(u16),
}

/// 等价 ASM `SymbolTable`（基于 `ClassReader` 预填充，只追加不原地修改旧槽位）。
struct SymbolTable {
    orig_entries: Vec<CpEntry>,
    orig_bsms: Vec<(u16, Vec<u16>)>,
    fresh_cp: bool,
    asm6_mode: bool,
    entries: Vec<CpEntry>,
    /// 所有可去重符号表索引：`(CpEntry) -> slot_index`
    index: HashMap<CpEntry, u16>,
    /// 原始 + 追加的 BootstrapMethods：`(bsm_ref_cp_idx, Vec<bsm_arg_cp_idx>)`
    bsms: Vec<(u16, Vec<u16>)>,
    bsm_index: HashMap<(u16, Vec<u16>), u16>,
}

impl SymbolTable {
    fn from_parsed(
        orig_entries: Vec<CpEntry>,
        orig_bsms: Vec<(u16, Vec<u16>)>,
        fresh_cp: bool,
        asm6_mode: bool,
    ) -> Self {
        if fresh_cp {
            return Self {
                orig_entries,
                orig_bsms,
                fresh_cp: true,
                asm6_mode,
                entries: vec![CpEntry::Empty],
                index: HashMap::with_capacity(256),
                bsms: Vec::new(),
                bsm_index: HashMap::new(),
            };
        }
        let entries = orig_entries.clone();
        let bsms = orig_bsms.clone();
        let mut index = HashMap::with_capacity(entries.len() * 2);
        for (i, e) in entries.iter().enumerate().skip(1) {
            if !matches!(e, CpEntry::Empty) {
                index.entry(e.clone()).or_insert(i as u16);
            }
        }
        let mut bsm_index = HashMap::with_capacity(bsms.len() * 2);
        for (i, b) in bsms.iter().enumerate() {
            bsm_index.entry(b.clone()).or_insert(i as u16);
        }
        Self {
            orig_entries,
            orig_bsms,
            fresh_cp: false,
            asm6_mode,
            entries,
            index,
            bsms,
            bsm_index,
        }
    }

    fn orig_entry(&self, idx: u16) -> Option<&CpEntry> {
        self.orig_entries.get(idx as usize)
    }

    fn orig_bsm(&self, idx: u16) -> Option<&(u16, Vec<u16>)> {
        self.orig_bsms.get(idx as usize)
    }

    fn get_utf8(&self, idx: u16) -> Option<&str> {
        match self.orig_entries.get(idx as usize) {
            Some(CpEntry::Utf8(s)) => Some(s.as_str()),
            _ => None,
        }
    }

    fn get_class_name(&self, idx: u16) -> Option<&str> {
        match self.orig_entries.get(idx as usize) {
            Some(CpEntry::Class(ni)) => self.get_utf8(*ni),
            _ => None,
        }
    }

    fn get_nat(&self, idx: u16) -> Option<(&str, &str)> {
        match self.orig_entries.get(idx as usize) {
            Some(CpEntry::NameAndType(n, d)) => Some((self.get_utf8(*n)?, self.get_utf8(*d)?)),
            _ => None,
        }
    }

    fn copy_cp_const(&mut self, orig_idx: u16) -> u16 {
        if !self.fresh_cp || orig_idx == 0 {
            return orig_idx;
        }
        match self.orig_entries.get(orig_idx as usize).cloned() {
            Some(CpEntry::Utf8(s)) => self.add_utf8(&s),
            Some(CpEntry::Int(v)) => self.intern(CpEntry::Int(v)),
            Some(CpEntry::Float(v)) => self.intern(CpEntry::Float(v)),
            Some(CpEntry::Long(v)) => self.intern(CpEntry::Long(v)),
            Some(CpEntry::Double(v)) => self.intern(CpEntry::Double(v)),
            Some(CpEntry::String(ui)) => {
                let s = self.get_utf8(ui).unwrap_or_default().to_string();
                self.add_string(&s)
            }
            Some(CpEntry::Class(ui)) => {
                let s = self.get_utf8(ui).unwrap_or_default().to_string();
                self.add_class(&s)
            }
            Some(CpEntry::MethodType(ui)) => {
                let s = self.get_utf8(ui).unwrap_or_default().to_string();
                self.add_method_type(&s)
            }
            _ => orig_idx,
        }
    }

    fn attr_name(&mut self, name: &'static str) -> (u16, Option<&'static str>) {
        if self.fresh_cp {
            (0, Some(name))
        } else {
            (self.add_utf8(name), None)
        }
    }

    fn intern(&mut self, entry: CpEntry) -> u16 {
        if let Some(&idx) = self.index.get(&entry) {
            return idx;
        }
        let idx = self.entries.len() as u16;
        let is_wide = matches!(entry, CpEntry::Long(_) | CpEntry::Double(_));
        self.index.insert(entry.clone(), idx);
        self.entries.push(entry);
        if is_wide {
            self.entries.push(CpEntry::Empty);
        }
        idx
    }

    fn add_utf8(&mut self, s: &str) -> u16 {
        self.intern(CpEntry::Utf8(s.to_string()))
    }

    fn add_class(&mut self, internal_name: &str) -> u16 {
        let ni = self.add_utf8(internal_name);
        self.intern(CpEntry::Class(ni))
    }

    fn add_string(&mut self, s: &str) -> u16 {
        let ui = self.add_utf8(s);
        self.intern(CpEntry::String(ui))
    }

    fn add_method_type(&mut self, desc: &str) -> u16 {
        let di = self.add_utf8(desc);
        self.intern(CpEntry::MethodType(di))
    }

    fn add_nat(&mut self, name: &str, desc: &str) -> u16 {
        let ni = self.add_utf8(name);
        let di = self.add_utf8(desc);
        self.intern(CpEntry::NameAndType(ni, di))
    }

    fn add_fieldref(&mut self, owner: &str, name: &str, desc: &str) -> u16 {
        let ci = self.add_class(owner);
        let nat = self.add_nat(name, desc);
        self.intern(CpEntry::Fieldref(ci, nat))
    }

    fn add_methodref(&mut self, owner: &str, name: &str, desc: &str, is_interface: bool) -> u16 {
        let ci = self.add_class(owner);
        let nat = self.add_nat(name, desc);
        if is_interface {
            self.intern(CpEntry::InterfaceMethodref(ci, nat))
        } else {
            self.intern(CpEntry::Methodref(ci, nat))
        }
    }

    fn add_method_handle(
        &mut self,
        kind: u8,
        owner: &str,
        name: &str,
        desc: &str,
        is_interface: bool,
    ) -> u16 {
        let ref_idx = if kind <= 4 {
            self.add_fieldref(owner, name, desc)
        } else {
            self.add_methodref(owner, name, desc, is_interface)
        };
        self.intern(CpEntry::MethodHandle(kind, ref_idx))
    }

    fn add_bootstrap_method(&mut self, handle_idx: u16, args: Vec<u16>) -> u16 {
        let key = (handle_idx, args);
        if let Some(&idx) = self.bsm_index.get(&key) {
            return idx;
        }
        let idx = self.bsms.len() as u16;
        self.bsm_index.insert(key.clone(), idx);
        self.bsms.push(key);
        idx
    }

    fn add_invoke_dynamic(
        &mut self,
        name: &str,
        desc: &str,
        bsm_handle_idx: u16,
        bsm_args: Vec<u16>,
    ) -> u16 {
        let bsm_idx = self.add_bootstrap_method(bsm_handle_idx, bsm_args);
        let nat = self.add_nat(name, desc);
        self.intern(CpEntry::InvokeDynamic(bsm_idx, nat))
    }

    fn add_dynamic(
        &mut self,
        name: &str,
        desc: &str,
        bsm_handle_idx: u16,
        bsm_args: Vec<u16>,
    ) -> u16 {
        let bsm_idx = self.add_bootstrap_method(bsm_handle_idx, bsm_args);
        let nat = self.add_nat(name, desc);
        self.intern(CpEntry::Dynamic(bsm_idx, nat))
    }

    /// 序列化 `BootstrapMethods` 属性体（不含 6 字节属性头）。
    fn serialize_bsm_attr(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(2 + self.bsms.len() * 12);
        wu16(&mut out, self.bsms.len() as u16);
        for (h, args) in &self.bsms {
            wu16(&mut out, *h);
            wu16(&mut out, args.len() as u16);
            for &a in args {
                wu16(&mut out, a);
            }
        }
        out
    }
}

struct RawAttr {
    name: String,
    data: Vec<u8>,
}

struct RawMember {
    access_flags: u16,
    name_index: u16,
    descriptor_index: u16,
    attrs: Vec<RawAttr>,
}

struct OutAttr {
    name_index: u16,
    deferred_name: Option<&'static str>,
    data: Vec<u8>,
    code_sub_attrs: Vec<OutAttr>,
}

impl OutAttr {
    fn new(sym: &mut SymbolTable, name: &'static str, data: Vec<u8>) -> Self {
        let (name_index, deferred_name) = sym.attr_name(name);
        Self {
            name_index,
            deferred_name,
            data,
            code_sub_attrs: Vec::new(),
        }
    }
}

struct OutMember {
    access_flags: u16,
    name_index: u16,
    descriptor_index: u16,
    attrs: Vec<OutAttr>,
}

fn parse_cp(bytes: &[u8], pos: &mut usize) -> Result<Vec<CpEntry>> {
    let cp_count = ru16(bytes, pos)? as usize;
    let mut entries = Vec::with_capacity(cp_count + 64);
    entries.push(CpEntry::Empty);
    let mut i = 1usize;
    while i < cp_count {
        let tag = ru8(bytes, pos)?;
        let entry = match tag {
            1 => {
                let len = ru16(bytes, pos)? as usize;
                let s = decode_mutf8(&bytes[*pos..*pos + len]);
                *pos += len;
                CpEntry::Utf8(s)
            }
            3 => CpEntry::Int(ru32(bytes, pos)?),
            4 => CpEntry::Float(ru32(bytes, pos)?),
            5 => {
                let v = ru64(bytes, pos)?;
                entries.push(CpEntry::Long(v));
                entries.push(CpEntry::Empty);
                i += 2;
                continue;
            }
            6 => {
                let v = ru64(bytes, pos)?;
                entries.push(CpEntry::Double(v));
                entries.push(CpEntry::Empty);
                i += 2;
                continue;
            }
            7 => CpEntry::Class(ru16(bytes, pos)?),
            8 => CpEntry::String(ru16(bytes, pos)?),
            9 => CpEntry::Fieldref(ru16(bytes, pos)?, ru16(bytes, pos)?),
            10 => CpEntry::Methodref(ru16(bytes, pos)?, ru16(bytes, pos)?),
            11 => CpEntry::InterfaceMethodref(ru16(bytes, pos)?, ru16(bytes, pos)?),
            12 => CpEntry::NameAndType(ru16(bytes, pos)?, ru16(bytes, pos)?),
            15 => CpEntry::MethodHandle(ru8(bytes, pos)?, ru16(bytes, pos)?),
            16 => CpEntry::MethodType(ru16(bytes, pos)?),
            17 => CpEntry::Dynamic(ru16(bytes, pos)?, ru16(bytes, pos)?),
            18 => CpEntry::InvokeDynamic(ru16(bytes, pos)?, ru16(bytes, pos)?),
            19 => CpEntry::Module(ru16(bytes, pos)?),
            20 => CpEntry::Package(ru16(bytes, pos)?),
            other => {
                return Err(Error::Other(format!(
                    "class_renamer 未知常量池 tag={other} @ {pos}"
                )));
            }
        };
        entries.push(entry);
        i += 1;
    }
    Ok(entries)
}

fn parse_class_header(bytes: &[u8]) -> Result<(String, u16, Option<String>, Vec<String>)> {
    let mut pos = 0usize;
    let magic = ru32(bytes, &mut pos)?;
    if magic != 0xCAFE_BABE {
        return Err(Error::Other("非有效 class 文件".into()));
    }
    let _minor = ru16(bytes, &mut pos)?;
    let _major = ru16(bytes, &mut pos)?;
    let cp = parse_cp(bytes, &mut pos)?;
    let sym = SymbolTable::from_parsed(cp, Vec::new(), false, false);
    let access = ru16(bytes, &mut pos)?;
    let this_idx = ru16(bytes, &mut pos)?;
    let super_idx = ru16(bytes, &mut pos)?;
    let ifc_count = ru16(bytes, &mut pos)?;
    let this_cls = sym.get_class_name(this_idx).unwrap_or_default().to_string();
    let super_cls = if super_idx != 0 {
        sym.get_class_name(super_idx).map(|s| s.to_string())
    } else {
        None
    };
    let mut ifcs = Vec::with_capacity(ifc_count as usize);
    for _ in 0..ifc_count {
        let ii = ru16(bytes, &mut pos)?;
        if let Some(ic) = sym.get_class_name(ii) {
            ifcs.push(ic.to_string());
        }
    }
    Ok((this_cls, access, super_cls, ifcs))
}

fn read_raw_attrs(bytes: &[u8], pos: &mut usize, cp: &[CpEntry]) -> Result<Vec<RawAttr>> {
    let count = ru16(bytes, pos)? as usize;
    let mut attrs = Vec::with_capacity(count);
    for _ in 0..count {
        let ni = ru16(bytes, pos)?;
        let len = ru32(bytes, pos)? as usize;
        let data = bytes[*pos..*pos + len].to_vec();
        *pos += len;
        let name = match cp.get(ni as usize) {
            Some(CpEntry::Utf8(s)) => s.clone(),
            _ => String::new(),
        };
        attrs.push(RawAttr { name, data });
    }
    Ok(attrs)
}

fn read_raw_members(bytes: &[u8], pos: &mut usize, cp: &[CpEntry]) -> Result<Vec<RawMember>> {
    let count = ru16(bytes, pos)? as usize;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let access_flags = ru16(bytes, pos)?;
        let name_index = ru16(bytes, pos)?;
        let descriptor_index = ru16(bytes, pos)?;
        let attrs = read_raw_attrs(bytes, pos, cp)?;
        out.push(RawMember {
            access_flags,
            name_index,
            descriptor_index,
            attrs,
        });
    }
    Ok(out)
}

fn parse_bsms(data: &[u8]) -> Result<Vec<(u16, Vec<u16>)>> {
    let mut p = 0usize;
    let cnt = ru16(data, &mut p)? as usize;
    let mut bsms = Vec::with_capacity(cnt);
    for _ in 0..cnt {
        let h = ru16(data, &mut p)?;
        let argc = ru16(data, &mut p)? as usize;
        let mut args = Vec::with_capacity(argc);
        for _ in 0..argc {
            args.push(ru16(data, &mut p)?);
        }
        bsms.push((h, args));
    }
    Ok(bsms)
}

/// 核心重命名函数：严格按 ASM 9 `ClassWriter(classReader, 0)` + `ForgeAutoRenamingTool` 语义重命名单个 `.class`。
fn remap_class_bytes(
    bytes: &[u8],
    mappings: &MappingSet,
    hierarchy: &ClassHierarchy,
    src_fix: bool,
    fresh_cp: bool,
    asm6_mode: bool,
) -> Result<(Vec<u8>, usize)> {
    let mut pos = 0usize;
    let magic = ru32(bytes, &mut pos)?;
    if magic != 0xCAFE_BABE {
        return Ok((bytes.to_vec(), 0));
    }
    let minor = ru16(bytes, &mut pos)?;
    let major = ru16(bytes, &mut pos)?;
    let orig_cp = parse_cp(bytes, &mut pos)?;

    let access_flags = ru16(bytes, &mut pos)?;
    let orig_this_idx = ru16(bytes, &mut pos)?;
    let orig_super_idx = ru16(bytes, &mut pos)?;
    let ifc_count = ru16(bytes, &mut pos)? as usize;
    let mut orig_ifcs = Vec::with_capacity(ifc_count);
    for _ in 0..ifc_count {
        orig_ifcs.push(ru16(bytes, &mut pos)?);
    }

    let raw_fields = read_raw_members(bytes, &mut pos, &orig_cp)?;
    let raw_methods = read_raw_members(bytes, &mut pos, &orig_cp)?;
    let raw_class_attrs = read_raw_attrs(bytes, &mut pos, &orig_cp)?;

    // 预解析原始 BootstrapMethods 表（供 SymbolTable 预填充）
    let orig_bsms = raw_class_attrs
        .iter()
        .find(|a| a.name == "BootstrapMethods")
        .map(|a| parse_bsms(&a.data))
        .transpose()?
        .unwrap_or_default();

    let mut sym = SymbolTable::from_parsed(orig_cp, orig_bsms, fresh_cp, asm6_mode);
    let mut remapped_count = 0usize;

    let this_obf = sym
        .get_class_name(orig_this_idx)
        .unwrap_or_default()
        .to_string();
    let this_mapped = mappings.map_class(&this_obf).to_string();

    // =========================================================================
    // 1. ASM ClassReader.accept() — visit(version, access, name, sig, super, ifcs)
    // =========================================================================
    let out_this_idx = sym.add_class(&this_mapped);
    let mut out_cls_sig: Option<OutAttr> = None;
    if let Some(a) = raw_class_attrs.iter().find(|a| a.name == "Signature") {
        let mut p = 0;
        let orig_sig_idx = ru16(&a.data, &mut p)?;
        let orig_sig = sym.get_utf8(orig_sig_idx).unwrap_or_default().to_string();
        let new_sig = remap_signature(&orig_sig, mappings);
        let (name_idx, deferred_name) = sym.attr_name("Signature");
        let val_idx = sym.add_utf8(&new_sig);
        let mut d = Vec::with_capacity(2);
        wu16(&mut d, val_idx);
        out_cls_sig = Some(OutAttr {
            name_index: name_idx,
            deferred_name,
            data: d,
            code_sub_attrs: Vec::new(),
        });
    }
    let out_super_idx = if orig_super_idx != 0 {
        let sc = sym
            .get_class_name(orig_super_idx)
            .unwrap_or_default()
            .to_string();
        sym.add_class(mappings.map_class(&sc))
    } else {
        0
    };
    let mut out_ifcs = Vec::with_capacity(orig_ifcs.len());
    for &ii in &orig_ifcs {
        let ic = sym.get_class_name(ii).unwrap_or_default().to_string();
        out_ifcs.push(sym.add_class(mappings.map_class(&ic)));
    }

    // 2. visitSource（如果 src_fix=false 在此处理；src_fix=true 时，ASM 9 fresh_cp 下
    // SourceFixer 仍会在 visitSource 阶段先将原属性名/原值 "SourceFile" 入池，再于 visitEnd 写入新文件名）
    let mut out_source_file: Option<OutAttr> = None;
    if !src_fix {
        if let Some(a) = raw_class_attrs.iter().find(|a| a.name == "SourceFile") {
            let mut p = 0;
            let orig_idx = ru16(&a.data, &mut p)?;
            let val_idx = sym.copy_cp_const(orig_idx);
            let mut d = Vec::with_capacity(2);
            wu16(&mut d, val_idx);
            out_source_file = Some(OutAttr::new(&mut sym, "SourceFile", d));
        }
    } else if sym.fresh_cp && !sym.asm6_mode {
        if let Some(a) = raw_class_attrs.iter().find(|a| a.name == "SourceFile") {
            let mut p = 0;
            let orig_idx = ru16(&a.data, &mut p)?;
            let _ = sym.copy_cp_const(orig_idx);
            let _ = sym.add_utf8("SourceFile");
        }
    }

    // 3. visitNestHost
    let mut out_nest_host: Option<OutAttr> = None;
    if let Some(a) = raw_class_attrs.iter().find(|a| a.name == "NestHost") {
        let mut p = 0;
        let orig_idx = ru16(&a.data, &mut p)?;
        let cls = sym
            .get_class_name(orig_idx)
            .unwrap_or_default()
            .to_string();
        let (name_idx, deferred_name) = sym.attr_name("NestHost");
        let new_idx = sym.add_class(mappings.map_class(&cls));
        let mut d = Vec::with_capacity(2);
        wu16(&mut d, new_idx);
        out_nest_host = Some(OutAttr {
            name_index: name_idx,
            deferred_name,
            data: d,
            code_sub_attrs: Vec::new(),
        });
    }

    // 4. visitOuterClass (EnclosingMethod)
    let mut out_enclosing: Option<OutAttr> = None;
    if let Some(a) = raw_class_attrs.iter().find(|a| a.name == "EnclosingMethod") {
        let mut p = 0;
        let cls_idx = ru16(&a.data, &mut p)?;
        let nat_idx = ru16(&a.data, &mut p)?;
        let owner_obf = sym
            .get_class_name(cls_idx)
            .unwrap_or_default()
            .to_string();
        let new_cls = sym.add_class(mappings.map_class(&owner_obf));
        let new_nat = if nat_idx != 0 {
            let (mname, mdesc) = sym
                .get_nat(nat_idx)
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .unwrap_or_default();
            let mapped_m = hierarchy
                .resolve_method(mappings, &owner_obf, &mname, &mdesc)
                .unwrap_or(&mname)
                .to_string();
            let mapped_d = mappings.map_descriptor(&mdesc);
            sym.add_nat(&mapped_m, &mapped_d)
        } else {
            0
        };
        let mut d = Vec::with_capacity(4);
        wu16(&mut d, new_cls);
        wu16(&mut d, new_nat);
        out_enclosing = Some(OutAttr::new(&mut sym, "EnclosingMethod", d));
    }

    // 5. Class Annotations (Visible, Invisible, TypeVisible, TypeInvisible)
    let mut out_cls_rva = None;
    let mut out_cls_ria = None;
    let mut out_cls_rvta = None;
    let mut out_cls_rita = None;
    for a in &raw_class_attrs {
        match a.name.as_str() {
            "RuntimeVisibleAnnotations" => {
                let d = remap_annotations_attr(&a.data, &mut sym, mappings, hierarchy)?;
                out_cls_rva = Some(OutAttr::new(&mut sym, "RuntimeVisibleAnnotations", d));
            }
            "RuntimeInvisibleAnnotations" => {
                let d = remap_annotations_attr(&a.data, &mut sym, mappings, hierarchy)?;
                out_cls_ria = Some(OutAttr::new(&mut sym, "RuntimeInvisibleAnnotations", d));
            }
            "RuntimeVisibleTypeAnnotations" => {
                let d = remap_type_annotations_attr(&a.data, &mut sym, mappings, hierarchy)?;
                out_cls_rvta = Some(OutAttr::new(&mut sym, "RuntimeVisibleTypeAnnotations", d));
            }
            "RuntimeInvisibleTypeAnnotations" => {
                let d = remap_type_annotations_attr(&a.data, &mut sym, mappings, hierarchy)?;
                out_cls_rita = Some(OutAttr::new(&mut sym, "RuntimeInvisibleTypeAnnotations", d));
            }
            _ => {}
        }
    }

    // 6. visitNestMember
    let mut out_nest_members: Option<OutAttr> = None;
    if let Some(a) = raw_class_attrs.iter().find(|a| a.name == "NestMembers") {
        let mut p = 0;
        let cnt = ru16(&a.data, &mut p)? as usize;
        let mut d = Vec::with_capacity(2 + cnt * 2);
        wu16(&mut d, cnt as u16);
        for _ in 0..cnt {
            let ci = ru16(&a.data, &mut p)?;
            let cname = sym.get_class_name(ci).unwrap_or_default().to_string();
            let new_ci = sym.add_class(mappings.map_class(&cname));
            wu16(&mut d, new_ci);
        }
        out_nest_members = Some(OutAttr::new(&mut sym, "NestMembers", d));
    }

    // 7. visitPermittedSubclass
    let mut out_permitted: Option<OutAttr> = None;
    if let Some(a) = raw_class_attrs
        .iter()
        .find(|a| a.name == "PermittedSubclasses")
    {
        let mut p = 0;
        let cnt = ru16(&a.data, &mut p)? as usize;
        let mut d = Vec::with_capacity(2 + cnt * 2);
        wu16(&mut d, cnt as u16);
        for _ in 0..cnt {
            let ci = ru16(&a.data, &mut p)?;
            let cname = sym.get_class_name(ci).unwrap_or_default().to_string();
            let new_ci = sym.add_class(mappings.map_class(&cname));
            wu16(&mut d, new_ci);
        }
        out_permitted = Some(OutAttr::new(&mut sym, "PermittedSubclasses", d));
    }

    // 8. visitInnerClass（同时记录非静态内部类的 outer 类名供 --ann-fix 使用）
    let mut non_static_outer_obf: Option<String> = None;
    let mut out_inner_classes: Option<OutAttr> = None;
    if let Some(a) = raw_class_attrs.iter().find(|a| a.name == "InnerClasses") {
        let mut p = 0;
        let cnt = ru16(&a.data, &mut p)? as usize;
        let mut d = Vec::with_capacity(2 + cnt * 8);
        wu16(&mut d, cnt as u16);
        for _ in 0..cnt {
            let inner_cls_idx = ru16(&a.data, &mut p)?;
            let outer_cls_idx = ru16(&a.data, &mut p)?;
            let inner_name_idx = ru16(&a.data, &mut p)?;
            let inner_acc = ru16(&a.data, &mut p)?;

            let inner_obf = sym
                .get_class_name(inner_cls_idx)
                .unwrap_or_default()
                .to_string();
            let inner_mapped = mappings.map_class(&inner_obf).to_string();
            let new_inner_cls = sym.add_class(&inner_mapped);

            let new_outer_cls = if outer_cls_idx != 0 {
                let outer_obf = sym
                    .get_class_name(outer_cls_idx)
                    .unwrap_or_default()
                    .to_string();
                if inner_obf == this_obf && (inner_acc & 0x0008) == 0 {
                    non_static_outer_obf = Some(outer_obf.clone());
                }
                sym.add_class(mappings.map_class(&outer_obf))
            } else {
                0
            };

            let new_inner_name = if inner_name_idx != 0 {
                let orig_in = sym.get_utf8(inner_name_idx).unwrap_or_default().to_string();
                let mapped_in = map_inner_class_name(&inner_obf, &inner_mapped, &orig_in);
                sym.add_utf8(&mapped_in)
            } else {
                0
            };

            wu16(&mut d, new_inner_cls);
            wu16(&mut d, new_outer_cls);
            wu16(&mut d, new_inner_name);
            wu16(&mut d, inner_acc);
        }
        out_inner_classes = Some(OutAttr::new(&mut sym, "InnerClasses", d));
    }

    // 9. visitRecordComponent (with --record-fix)
    let mut record_component_fields: HashSet<(String, String)> = HashSet::new();
    let mut deferred_record_components: Vec<(u16, u16, Vec<OutAttr>)> = Vec::new();
    let mut out_record: Option<OutAttr> = None;
    if let Some(a) = raw_class_attrs.iter().find(|a| a.name == "Record") {
        let mut p = 0;
        let cnt = ru16(&a.data, &mut p)? as usize;
        let mut d = Vec::new();
        if !sym.fresh_cp {
            wu16(&mut d, cnt as u16);
        }
        for _ in 0..cnt {
            let name_idx = ru16(&a.data, &mut p)?;
            let desc_idx = ru16(&a.data, &mut p)?;
            let orig_name = sym.get_utf8(name_idx).unwrap_or_default().to_string();
            let orig_desc = sym.get_utf8(desc_idx).unwrap_or_default().to_string();
            let mapped_name = hierarchy
                .resolve_field(mappings, &this_obf, &orig_name)
                .unwrap_or(&orig_name)
                .to_string();
            record_component_fields.insert((orig_name.clone(), orig_desc.clone()));
            let mapped_desc = mappings.map_descriptor(&orig_desc);
            let new_ni = sym.add_utf8(&mapped_name);
            let new_di = sym.add_utf8(&mapped_desc);

            let acnt = ru16(&a.data, &mut p)? as usize;
            let mut comp_attrs = Vec::with_capacity(acnt);
            for _ in 0..acnt {
                let ani = ru16(&a.data, &mut p)?;
                let alen = ru32(&a.data, &mut p)? as usize;
                let adata = &a.data[p..p + alen];
                p += alen;
                let aname = sym.get_utf8(ani).unwrap_or_default().to_string();
                match aname.as_str() {
                    "Signature" => {
                        let mut sp = 0;
                        let si = ru16(adata, &mut sp)?;
                        let os = sym.get_utf8(si).unwrap_or_default().to_string();
                        let ns = remap_signature(&os, mappings);
                        let new_si = sym.add_utf8(&ns);
                        let mut sd = Vec::with_capacity(2);
                        wu16(&mut sd, new_si);
                        comp_attrs.push(OutAttr::new(&mut sym, "Signature", sd));
                    }
                    "RuntimeVisibleAnnotations" => {
                        let rd = remap_annotations_attr(adata, &mut sym, mappings, hierarchy)?;
                        comp_attrs.push(OutAttr::new(&mut sym, "RuntimeVisibleAnnotations", rd));
                    }
                    "RuntimeInvisibleAnnotations" => {
                        let rd = remap_annotations_attr(adata, &mut sym, mappings, hierarchy)?;
                        comp_attrs.push(OutAttr::new(&mut sym, "RuntimeInvisibleAnnotations", rd));
                    }
                    "RuntimeVisibleTypeAnnotations" => {
                        let rd = remap_type_annotations_attr(adata, &mut sym, mappings, hierarchy)?;
                        comp_attrs.push(OutAttr::new(&mut sym, "RuntimeVisibleTypeAnnotations", rd));
                    }
                    "RuntimeInvisibleTypeAnnotations" => {
                        let rd = remap_type_annotations_attr(adata, &mut sym, mappings, hierarchy)?;
                        comp_attrs.push(OutAttr::new(&mut sym, "RuntimeInvisibleTypeAnnotations", rd));
                    }
                    _ => {
                        comp_attrs.push(OutAttr {
                            name_index: sym.add_utf8(&aname),
                            deferred_name: None,
                            data: adata.to_vec(),
                            code_sub_attrs: Vec::new(),
                        });
                    }
                }
            }
            if sym.fresh_cp {
                deferred_record_components.push((new_ni, new_di, comp_attrs));
            } else {
                wu16(&mut d, new_ni);
                wu16(&mut d, new_di);
                write_out_attrs(&mut d, &comp_attrs);
            }
        }
        out_record = Some(OutAttr::new(&mut sym, "Record", d));
    }

    // =========================================================================
    // 10. visitField (in input order)
    // =========================================================================
    let mut out_fields = Vec::with_capacity(raw_fields.len());
    for f in &raw_fields {
        let orig_name = sym.get_utf8(f.name_index).unwrap_or_default().to_string();
        let orig_desc = sym
            .get_utf8(f.descriptor_index)
            .unwrap_or_default()
            .to_string();
        let mapped_name = hierarchy
            .resolve_field(mappings, &this_obf, &orig_name)
            .unwrap_or(&orig_name)
            .to_string();
        if mapped_name != orig_name {
            remapped_count += 1;
        }
        let mapped_desc = mappings.map_descriptor(&orig_desc);
        let new_ni = sym.add_utf8(&mapped_name);
        let new_di = sym.add_utf8(&mapped_desc);

        // ASM FieldWriter attribute order:
        // ConstantValue, Synthetic, Deprecated, Signature, RVA, RIA, RVTA, RITA
        let mut f_cv = None;
        let mut f_syn = None;
        let mut f_dep = None;
        let mut f_sig = None;
        let mut f_rva = None;
        let mut f_ria = None;
        let mut f_rvta = None;
        let mut f_rita = None;

        // First: Signature & ConstantValue (interned in visitField)
        if let Some(a) = f.attrs.iter().find(|a| a.name == "Signature") {
            let mut sp = 0;
            let si = ru16(&a.data, &mut sp)?;
            let os = sym.get_utf8(si).unwrap_or_default().to_string();
            let ns = remap_signature(&os, mappings);
            let new_si = sym.add_utf8(&ns);
            let mut sd = Vec::with_capacity(2);
            wu16(&mut sd, new_si);
            f_sig = Some(OutAttr::new(&mut sym, "Signature", sd));
        }
        if let Some(a) = f.attrs.iter().find(|a| a.name == "ConstantValue") {
            let mut cp = 0;
            let orig_cv = ru16(&a.data, &mut cp)?;
            let new_cv = sym.copy_cp_const(orig_cv);
            let mut cd = Vec::with_capacity(2);
            wu16(&mut cd, new_cv);
            f_cv = Some(OutAttr::new(&mut sym, "ConstantValue", cd));
        }
        if let Some(a) = f.attrs.iter().find(|a| a.name == "Synthetic") {
            f_syn = Some(OutAttr::new(&mut sym, "Synthetic", a.data.clone()));
        }
        if let Some(a) = f.attrs.iter().find(|a| a.name == "Deprecated") {
            f_dep = Some(OutAttr::new(&mut sym, "Deprecated", a.data.clone()));
        }
        for a in &f.attrs {
            match a.name.as_str() {
                "RuntimeVisibleAnnotations" => {
                    let rd = remap_annotations_attr(&a.data, &mut sym, mappings, hierarchy)?;
                    f_rva = Some(OutAttr::new(&mut sym, "RuntimeVisibleAnnotations", rd));
                }
                "RuntimeInvisibleAnnotations" => {
                    let rd = remap_annotations_attr(&a.data, &mut sym, mappings, hierarchy)?;
                    f_ria = Some(OutAttr::new(&mut sym, "RuntimeInvisibleAnnotations", rd));
                }
                "RuntimeVisibleTypeAnnotations" => {
                    let rd = remap_type_annotations_attr(&a.data, &mut sym, mappings, hierarchy)?;
                    f_rvta = Some(OutAttr::new(&mut sym, "RuntimeVisibleTypeAnnotations", rd));
                }
                "RuntimeInvisibleTypeAnnotations" => {
                    let rd = remap_type_annotations_attr(&a.data, &mut sym, mappings, hierarchy)?;
                    f_rita = Some(OutAttr::new(&mut sym, "RuntimeInvisibleTypeAnnotations", rd));
                }
                _ => {}
            }
        }

        let mut attrs = Vec::new();
        for opt in [f_cv, f_syn, f_sig, f_dep, f_rva, f_ria, f_rvta, f_rita] {
            if let Some(a) = opt {
                attrs.push(a);
            }
        }
        // RecordFixer (--record-fix): Record 组件对应的非静态 final 字段补齐 ACC_PRIVATE (0x0002)
        let mut field_access = f.access_flags;
        if (field_access & 0x0008) == 0
            && (field_access & 0x0010) != 0
            && record_component_fields.contains(&(orig_name.clone(), orig_desc.clone()))
        {
            field_access = (field_access & !0x0005) | 0x0002;
        }
        out_fields.push(OutMember {
            access_flags: field_access,
            name_index: new_ni,
            descriptor_index: new_di,
            attrs,
        });
    }

    // =========================================================================
    // 11. visitMethod (in input order)
    // =========================================================================
    let mut out_methods = Vec::with_capacity(raw_methods.len());
    for m in &raw_methods {
        let orig_name = sym.get_utf8(m.name_index).unwrap_or_default().to_string();
        let orig_desc = sym
            .get_utf8(m.descriptor_index)
            .unwrap_or_default()
            .to_string();
        let mapped_name = hierarchy
            .resolve_method(mappings, &this_obf, &orig_name, &orig_desc)
            .unwrap_or(&orig_name)
            .to_string();
        if mapped_name != orig_name {
            remapped_count += 1;
        }
        let mapped_desc = mappings.map_descriptor(&orig_desc);
        let new_ni = sym.add_utf8(&mapped_name);
        let new_di = sym.add_utf8(&mapped_desc);

        // Build param slot -> mapped_param_name map from TSRG2 params
        let param_slot_map = build_param_slot_map(
            m.access_flags,
            &orig_desc,
            hierarchy.resolve_params(mappings, &this_obf, &orig_name, &orig_desc),
        );

        let mut m_sig = None;
        let mut m_exc = None;
        let mut m_syn = None;
        let mut m_dep = None;
        let mut m_ad = None;
        let mut m_rva = None;
        let mut m_ria = None;
        let mut m_rvta = None;
        let mut m_rita = None;
        let mut m_rvpa = None;
        let mut m_ripa = None;
        let mut m_mp = None;
        let mut m_code = None;

        // 11a. Method header attrs visited in visitMethod: Signature, Exceptions
        if let Some(a) = m.attrs.iter().find(|a| a.name == "Signature") {
            let mut sp = 0;
            let si = ru16(&a.data, &mut sp)?;
            let os = sym.get_utf8(si).unwrap_or_default().to_string();
            let ns = remap_signature(&os, mappings);
            let new_si = sym.add_utf8(&ns);
            let mut sd = Vec::with_capacity(2);
            wu16(&mut sd, new_si);
            m_sig = Some(OutAttr::new(&mut sym, "Signature", sd));
        }
        if let Some(a) = m.attrs.iter().find(|a| a.name == "Exceptions") {
            let mut ep = 0;
            let cnt = ru16(&a.data, &mut ep)? as usize;
            let mut ed = Vec::with_capacity(2 + cnt * 2);
            wu16(&mut ed, cnt as u16);
            for _ in 0..cnt {
                let ci = ru16(&a.data, &mut ep)?;
                let cname = sym.get_class_name(ci).unwrap_or_default().to_string();
                let new_ci = sym.add_class(mappings.map_class(&cname));
                wu16(&mut ed, new_ci);
            }
            m_exc = Some(OutAttr::new(&mut sym, "Exceptions", ed));
        }
        if let Some(a) = m.attrs.iter().find(|a| a.name == "Synthetic") {
            m_syn = Some(OutAttr::new(&mut sym, "Synthetic", a.data.clone()));
        }
        if let Some(a) = m.attrs.iter().find(|a| a.name == "Deprecated") {
            m_dep = Some(OutAttr::new(&mut sym, "Deprecated", a.data.clone()));
        }

        // 11b. MethodParameters / Annotations (ASM visits these BEFORE Code)
        if let Some(a) = m.attrs.iter().find(|a| a.name == "MethodParameters") {
            let mp_data = if sym.fresh_cp && !a.data.is_empty() {
                let mut mp = 0;
                let cnt = ru8(&a.data, &mut mp)? as usize;
                let mut out_mp = Vec::with_capacity(a.data.len());
                out_mp.push(cnt as u8);
                for _ in 0..cnt {
                    let ni = ru16(&a.data, &mut mp)?;
                    let acc = ru16(&a.data, &mut mp)?;
                    wu16(&mut out_mp, sym.copy_cp_const(ni));
                    wu16(&mut out_mp, acc);
                }
                out_mp
            } else {
                a.data.clone()
            };
            m_mp = Some(OutAttr::new(&mut sym, "MethodParameters", mp_data));
        }
        if let Some(a) = m.attrs.iter().find(|a| a.name == "AnnotationDefault") {
            let mut ap = 0;
            let mut out_d = Vec::new();
            remap_element_value(&a.data, &mut ap, &mut out_d, &mut sym, mappings, hierarchy)?;
            m_ad = Some(OutAttr::new(&mut sym, "AnnotationDefault", out_d));
        }
        for a in &m.attrs {
            match a.name.as_str() {
                "RuntimeVisibleAnnotations" => {
                    let rd = remap_annotations_attr(&a.data, &mut sym, mappings, hierarchy)?;
                    m_rva = Some(OutAttr::new(&mut sym, "RuntimeVisibleAnnotations", rd));
                }
                "RuntimeInvisibleAnnotations" => {
                    let rd = remap_annotations_attr(&a.data, &mut sym, mappings, hierarchy)?;
                    m_ria = Some(OutAttr::new(&mut sym, "RuntimeInvisibleAnnotations", rd));
                }
                "RuntimeVisibleTypeAnnotations" => {
                    let rd = remap_type_annotations_attr(&a.data, &mut sym, mappings, hierarchy)?;
                    m_rvta = Some(OutAttr::new(&mut sym, "RuntimeVisibleTypeAnnotations", rd));
                }
                "RuntimeInvisibleTypeAnnotations" => {
                    let rd = remap_type_annotations_attr(&a.data, &mut sym, mappings, hierarchy)?;
                    m_rita = Some(OutAttr::new(&mut sym, "RuntimeInvisibleTypeAnnotations", rd));
                }
                "RuntimeVisibleParameterAnnotations" => {
                    let shift = if sym.fresh_cp { 0 } else { compute_param_ann_shift(
                        access_flags,
                        &orig_name,
                        &orig_desc,
                        non_static_outer_obf.as_deref(),
                        a.data.first().copied().unwrap_or(0),
                    ) };
                    if let Some(rd) = remap_param_annotations_attr(&a.data, shift, &mut sym, mappings, hierarchy)? {
                        m_rvpa = Some(OutAttr::new(&mut sym, "RuntimeVisibleParameterAnnotations", rd));
                    }
                }
                "RuntimeInvisibleParameterAnnotations" => {
                    let shift = if sym.fresh_cp { 0 } else { compute_param_ann_shift(
                        access_flags,
                        &orig_name,
                        &orig_desc,
                        non_static_outer_obf.as_deref(),
                        a.data.first().copied().unwrap_or(0),
                    ) };
                    if let Some(rd) = remap_param_annotations_attr(&a.data, shift, &mut sym, mappings, hierarchy)? {
                        m_ripa = Some(OutAttr::new(&mut sym, "RuntimeInvisibleParameterAnnotations", rd));
                    }
                }
                _ => {}
            }
        }

        // 11c. Code attribute
        if let Some(a) = m.attrs.iter().find(|a| a.name == "Code") {
            let (code_data, code_sub_attrs) = remap_code_attr(
                &a.data,
                &mut sym,
                mappings,
                hierarchy,
                &param_slot_map,
            )?;
            let mut attr = OutAttr::new(&mut sym, "Code", code_data);
            attr.code_sub_attrs = code_sub_attrs;
            m_code = Some(attr);
        }

        // ASM MethodWriter.putMethodInfo() attribute order:
        // Code, Exceptions, Synthetic, Deprecated, Signature, RVA, RIA, RVTA, RITA, RVPA, RIPA, AnnotationDefault, MethodParameters
        let mut attrs = Vec::new();
        for opt in [
            m_code, m_exc, m_syn, m_sig, m_dep, m_rva, m_ria, m_rvta, m_rita, m_rvpa, m_ripa,
            m_ad, m_mp,
        ] {
            if let Some(a) = opt {
                attrs.push(a);
            }
        }
        out_methods.push(OutMember {
            access_flags: m.access_flags,
            name_index: new_ni,
            descriptor_index: new_di,
            attrs,
        });
    }

    // =========================================================================
    // 12. visitEnd() — SourceFixer (--src-fix)
    // =========================================================================
    let mut deferred_src_fix_name: Option<String> = None;
    if src_fix {
        let top = this_mapped
            .rsplit('/')
            .next()
            .unwrap_or(&this_mapped)
            .split('$')
            .next()
            .unwrap_or(&this_mapped);
        let src_name = format!("{top}.java");
        if sym.fresh_cp && !sym.asm6_mode {
            // ASM 9 fresh_cp + SourceFixer: SourceFile 属性名已在 visitSource 入池，
            // 新文件名在 Pass 2（toByteArray 全部属性名入池之后）追加到常量池末尾。
            deferred_src_fix_name = Some(src_name);
        } else {
            let (name_idx, deferred_name) = sym.attr_name("SourceFile");
            let val_idx = sym.add_utf8(&src_name);
            let mut d = Vec::with_capacity(2);
            wu16(&mut d, val_idx);
            out_source_file = Some(OutAttr {
                name_index: name_idx,
                deferred_name,
                data: d,
                code_sub_attrs: Vec::new(),
            });
        }
    }

    // BootstrapMethods 属性（如果非空）
    let out_bsm = if !sym.bsms.is_empty() {
        let d = sym.serialize_bsm_attr();
        Some(OutAttr::new(&mut sym, "BootstrapMethods", d))
    } else {
        None
    };

    let out_cls_syn = raw_class_attrs
        .iter()
        .find(|a| a.name == "Synthetic")
        .map(|a| OutAttr::new(&mut sym, "Synthetic", a.data.clone()));
    let out_cls_dep = raw_class_attrs
        .iter()
        .find(|a| a.name == "Deprecated")
        .map(|a| OutAttr::new(&mut sym, "Deprecated", a.data.clone()));

    // ASM ClassWriter.toByteArray() class attribute order:
    // InnerClasses, EnclosingMethod, Synthetic, Signature, SourceFile, Deprecated,
    // RVA, RIA, RVTA, RITA, BootstrapMethods, NestHost, NestMembers, PermittedSubclasses, Record
    let mut final_class_attrs = Vec::new();
    for opt in [
        out_inner_classes,
        out_enclosing,
        out_cls_syn,
        out_cls_sig,
        out_source_file,
        out_cls_dep,
        out_cls_rva,
        out_cls_ria,
        out_cls_rvta,
        out_cls_rita,
        out_bsm,
        out_nest_host,
        out_nest_members,
        out_permitted,
        out_record,
    ] {
        if let Some(a) = opt {
            final_class_attrs.push(a);
        }
    }

    if sym.fresh_cp {
        // ClassWriter(0).toByteArray() 精确属性名常量池写入顺序：
        // 1) 每个 FieldWriter.getSize()
        for f in &mut out_fields {
            for a in &mut f.attrs {
                if let Some(dn) = a.deferred_name.take() {
                    a.name_index = sym.add_utf8(dn);
                }
            }
        }
        // 2) 每个 MethodWriter.getSize()（Code 后紧跟其子属性 LNT/LVT/LVTT/SMT/RVTA/RITA）
        for m in &mut out_methods {
            for a in &mut m.attrs {
                if let Some(dn) = a.deferred_name.take() {
                    a.name_index = sym.add_utf8(dn);
                }
                if a.name_index == sym.index.get(&CpEntry::Utf8("Code".to_string())).copied().unwrap_or(u16::MAX) {
                    for sa in &mut a.code_sub_attrs {
                        if let Some(sdn) = sa.deferred_name.take() {
                            sa.name_index = sym.add_utf8(sdn);
                        }
                    }
                    write_out_attrs(&mut a.data, &a.code_sub_attrs);
                    a.code_sub_attrs.clear();
                }
            }
        }
        // 3) ClassWriter.toByteArray() 类级属性（保持 final_class_attrs 的精确 ASM 顺序）
        for a in &mut final_class_attrs {
            let is_record = a.deferred_name == Some("Record");
            if let Some(dn) = a.deferred_name.take() {
                a.name_index = sym.add_utf8(dn);
            }
            if is_record {
                let mut rd = Vec::new();
                wu16(&mut rd, deferred_record_components.len() as u16);
                for (ni, di, comp_attrs) in &mut deferred_record_components {
                    wu16(&mut rd, *ni);
                    wu16(&mut rd, *di);
                    for ca in comp_attrs.iter_mut() {
                        if let Some(cdn) = ca.deferred_name.take() {
                            ca.name_index = sym.add_utf8(cdn);
                        }
                    }
                    write_out_attrs(&mut rd, comp_attrs);
                }
                a.data = rd;
            }
        }
        // 4) ASM 9 SourceFixer（Pass 2）：在所有属性名入池后再追加新 SourceFile 文件名
        if let Some(src_name) = deferred_src_fix_name {
            let name_idx = sym.add_utf8("SourceFile");
            let val_idx = sym.add_utf8(&src_name);
            let mut d = Vec::with_capacity(2);
            wu16(&mut d, val_idx);
            // ASM 9 ClassWriter.toByteArray() 标准顺序：
            // InnerClasses -> EnclosingMethod -> Synthetic -> Deprecated -> Signature -> SourceFile -> ...
            let before_sf: Vec<u16> = [
                "InnerClasses",
                "EnclosingMethod",
                "Signature",
            ]
            .iter()
            .filter_map(|n| sym.index.get(&CpEntry::Utf8((*n).to_string())).copied())
            .collect();
            let insert_pos = final_class_attrs
                .iter()
                .rposition(|a| before_sf.contains(&a.name_index))
                .map(|i| i + 1)
                .unwrap_or(0);
            final_class_attrs.insert(
                insert_pos,
                OutAttr {
                    name_index: name_idx,
                    deferred_name: None,
                    data: d,
                    code_sub_attrs: Vec::new(),
                },
            );
        }
    }

    // =========================================================================
    // 13. 序列化输出 `.class` 字节流
    // =========================================================================
    let mut out = Vec::with_capacity(bytes.len() + 1024);
    wu32(&mut out, 0xCAFE_BABE);
    wu16(&mut out, minor);
    wu16(&mut out, major);
    write_cp(&mut out, &sym.entries);
    wu16(&mut out, access_flags);
    wu16(&mut out, out_this_idx);
    wu16(&mut out, out_super_idx);
    wu16(&mut out, out_ifcs.len() as u16);
    for ii in out_ifcs {
        wu16(&mut out, ii);
    }
    write_out_members(&mut out, &out_fields);
    write_out_members(&mut out, &out_methods);
    write_out_attrs(&mut out, &final_class_attrs);

    Ok((out, remapped_count))
}

fn build_param_slot_map(
    access_flags: u16,
    method_desc: &str,
    params: Option<&[(u32, String, String)]>,
) -> HashMap<u16, String> {
    let mut map = HashMap::new();
    let Some(plist) = params else {
        return map;
    };
    if plist.is_empty() {
        return map;
    }
    let is_static = (access_flags & 0x0008) != 0;
    let param_slots = compute_param_lvt_slots(is_static, method_desc);
    for (pidx, _obf, mapped) in plist {
        if let Some(&slot) = param_slots.get(*pidx as usize) {
            map.insert(slot, mapped.clone());
        }
    }
    map
}

fn compute_param_lvt_slots(is_static: bool, desc: &str) -> Vec<u16> {
    let mut slots = Vec::new();
    let mut cur_slot: u16 = if is_static { 0 } else { 1 };
    let bytes = desc.as_bytes();
    let mut i = 1usize; // skip '('
    while i < bytes.len() && bytes[i] != b')' {
        slots.push(cur_slot);
        match bytes[i] {
            b'J' | b'D' => {
                cur_slot += 2;
                i += 1;
            }
            b'L' => {
                cur_slot += 1;
                while i < bytes.len() && bytes[i] != b';' {
                    i += 1;
                }
                i += 1;
            }
            b'[' => {
                cur_slot += 1;
                while i < bytes.len() && bytes[i] == b'[' {
                    i += 1;
                }
                if i < bytes.len() && bytes[i] == b'L' {
                    while i < bytes.len() && bytes[i] != b';' {
                        i += 1;
                    }
                }
                i += 1;
            }
            _ => {
                cur_slot += 1;
                i += 1;
            }
        }
    }
    slots
}

/// 映射 `Code` 属性（严格按 ASM `ClassReader.readCode()` 的访问顺序：
/// TryCatch -> Instructions + StackMapTable 交错 -> LocalVariableTable / LVTT -> LineNumberTable）。
fn remap_code_attr(
    data: &[u8],
    sym: &mut SymbolTable,
    mappings: &MappingSet,
    hierarchy: &ClassHierarchy,
    param_slot_map: &HashMap<u16, String>,
) -> Result<(Vec<u8>, Vec<OutAttr>)> {
    let mut p = 0usize;
    let max_stack = ru16(data, &mut p)?;
    let max_locals = ru16(data, &mut p)?;
    let code_len = ru32(data, &mut p)? as usize;
    let orig_code = &data[p..p + code_len];
    p += code_len;

    // 1. 解析异常表
    let exc_cnt = ru16(data, &mut p)? as usize;
    let mut exc_table = Vec::with_capacity(exc_cnt);
    for _ in 0..exc_cnt {
        let start_pc = ru16(data, &mut p)?;
        let end_pc = ru16(data, &mut p)?;
        let handler_pc = ru16(data, &mut p)?;
        let catch_type = ru16(data, &mut p)?;
        exc_table.push((start_pc, end_pc, handler_pc, catch_type));
    }

    // 2. 解析 Code 子属性
    let sub_cnt = ru16(data, &mut p)? as usize;
    let mut raw_sub_attrs = Vec::with_capacity(sub_cnt);
    for _ in 0..sub_cnt {
        let ani = ru16(data, &mut p)?;
        let alen = ru32(data, &mut p)? as usize;
        let adata = &data[p..p + alen];
        p += alen;
        let aname = sym.get_utf8(ani).unwrap_or_default().to_string();
        raw_sub_attrs.push((aname, adata));
    }

    // =========================================================================
    // ASM ClassReader.readCode() 访问序 Step A: TryCatchBlock catch_type
    // =========================================================================
    let mut out_exc_table = Vec::with_capacity(exc_cnt);
    for (sp, ep, hp, ct) in exc_table {
        let new_ct = if ct != 0 {
            let cname = sym.get_class_name(ct).unwrap_or_default().to_string();
            sym.add_class(mappings.map_class(&cname))
        } else {
            0
        };
        out_exc_table.push((sp, ep, hp, new_ct));
    }

    // 预解析 StackMapTable 帧及其对应的 bytecode offset，以便与指令按 PC 交错访问！
    let mut parsed_smt: Option<Vec<SmtFrame>> = None;
    let mut smt_by_pc: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    if let Some((_, smt_bytes)) = raw_sub_attrs.iter().find(|(n, _)| n == "StackMapTable") {
        let frames = parse_stack_map_table(smt_bytes)?;
        let mut cur_pc: i32 = -1;
        for (idx, f) in frames.iter().enumerate() {
            let delta = f.offset_delta() as i32;
            cur_pc = if idx == 0 { delta } else { cur_pc + delta + 1 };
            smt_by_pc.entry(cur_pc.max(0) as usize).or_default().push(idx);
        }
        parsed_smt = Some(frames);
    }

    // =========================================================================
    // ASM ClassReader.readCode() 访问序 Step B: Instructions + StackMapTable 交错
    // =========================================================================
    let mut new_code = orig_code.to_vec();
    let mut pc = 0usize;
    let mut widened_ldcs: HashMap<usize, u16> = HashMap::new();
    while pc < new_code.len() {
        // 先访问位于当前 PC 的 StackMapTable 帧中的 ITEM_Object 类引用
        if let Some(frame_indices) = smt_by_pc.get(&pc) {
            if let Some(frames) = parsed_smt.as_mut() {
                for &fi in frame_indices {
                    remap_smt_frame(&mut frames[fi], sym, mappings);
                }
            }
        }

        let op = new_code[pc];
        match op {
            // ldc (1-byte cp index)
            0x12 => {
                let idx = new_code[pc + 1] as u16;
                let new_idx = remap_ldc_cp_index(idx, sym, mappings, hierarchy);
                if new_idx <= 255 {
                    new_code[pc + 1] = new_idx as u8;
                } else {
                    widened_ldcs.insert(pc, new_idx);
                }
                pc += 2;
            }
            // ldc_w / ldc2_w (2-byte cp index)
            0x13 | 0x14 => {
                let idx = u16::from_be_bytes([new_code[pc + 1], new_code[pc + 2]]);
                let new_idx = remap_ldc_cp_index(idx, sym, mappings, hierarchy);
                if op == 0x13 && sym.fresh_cp && new_idx <= 255 {
                    widened_ldcs.insert(pc, new_idx);
                } else {
                    new_code[pc + 1..pc + 3].copy_from_slice(&new_idx.to_be_bytes());
                }
                pc += 3;
            }
            // Fieldref: getstatic, putstatic, getfield, putfield
            0xb2 | 0xb3 | 0xb4 | 0xb5 => {
                let idx = u16::from_be_bytes([new_code[pc + 1], new_code[pc + 2]]);
                let new_idx = remap_fieldref_cp_index(idx, sym, mappings, hierarchy);
                new_code[pc + 1..pc + 3].copy_from_slice(&new_idx.to_be_bytes());
                pc += 3;
            }
            // Methodref / InterfaceMethodref: invokevirtual, invokespecial, invokestatic
            0xb6 | 0xb7 | 0xb8 => {
                let idx = u16::from_be_bytes([new_code[pc + 1], new_code[pc + 2]]);
                let new_idx = remap_methodref_cp_index(idx, sym, mappings, hierarchy);
                new_code[pc + 1..pc + 3].copy_from_slice(&new_idx.to_be_bytes());
                pc += 3;
            }
            // invokeinterface (2-byte cp index + count + 0)
            0xb9 => {
                let idx = u16::from_be_bytes([new_code[pc + 1], new_code[pc + 2]]);
                let new_idx = remap_methodref_cp_index(idx, sym, mappings, hierarchy);
                new_code[pc + 1..pc + 3].copy_from_slice(&new_idx.to_be_bytes());
                pc += 5;
            }
            // invokedynamic (2-byte cp index + 0 + 0)
            0xba => {
                let idx = u16::from_be_bytes([new_code[pc + 1], new_code[pc + 2]]);
                let new_idx = remap_indy_cp_index(idx, sym, mappings, hierarchy);
                new_code[pc + 1..pc + 3].copy_from_slice(&new_idx.to_be_bytes());
                pc += 5;
            }
            // Class: new, anewarray, checkcast, instanceof
            0xbb | 0xbd | 0xc0 | 0xc1 => {
                let idx = u16::from_be_bytes([new_code[pc + 1], new_code[pc + 2]]);
                let new_idx = remap_class_cp_index(idx, sym, mappings);
                new_code[pc + 1..pc + 3].copy_from_slice(&new_idx.to_be_bytes());
                pc += 3;
            }
            // multianewarray (2-byte cp index + 1-byte dims)
            0xc5 => {
                let idx = u16::from_be_bytes([new_code[pc + 1], new_code[pc + 2]]);
                let new_idx = remap_class_cp_index(idx, sym, mappings);
                new_code[pc + 1..pc + 3].copy_from_slice(&new_idx.to_be_bytes());
                pc += 4;
            }
            // tableswitch
            0xaa => {
                let pad = (4 - ((pc + 1) % 4)) % 4;
                let base = pc + 1 + pad;
                let low = i32::from_be_bytes([
                    new_code[base + 4],
                    new_code[base + 5],
                    new_code[base + 6],
                    new_code[base + 7],
                ]);
                let high = i32::from_be_bytes([
                    new_code[base + 8],
                    new_code[base + 9],
                    new_code[base + 10],
                    new_code[base + 11],
                ]);
                let count = (high - low + 1).max(0) as usize;
                pc = base + 12 + count * 4;
            }
            // lookupswitch
            0xab => {
                let pad = (4 - ((pc + 1) % 4)) % 4;
                let base = pc + 1 + pad;
                let npairs = i32::from_be_bytes([
                    new_code[base + 4],
                    new_code[base + 5],
                    new_code[base + 6],
                    new_code[base + 7],
                ])
                .max(0) as usize;
                pc = base + 8 + npairs * 8;
            }
            // wide
            0xc4 => {
                let sub = new_code[pc + 1];
                pc += if sub == 0x84 { 6 } else { 4 };
            }
            _ => {
                pc += instr_len(op);
            }
        }
    }

    // 处理任何位于 code_len 末尾（或未命中的）SMT 帧
    if let Some(frames) = parsed_smt.as_mut() {
        for (&fpc, indices) in &smt_by_pc {
            if fpc >= new_code.len() {
                for &fi in indices {
                    remap_smt_frame(&mut frames[fi], sym, mappings);
                }
            }
        }
    }

    // 若发生了 ldc (0x12) -> ldc_w (0x13) 宽化，重定位字节码指令、分支、switch、异常表、SMT、LNT、LVT/LVTT
    let mut pc_map: Option<Vec<usize>> = None;
    if !widened_ldcs.is_empty() {
        let (relocated_code, map) = widen_ldc_instructions(&new_code, &widened_ldcs);
        new_code = relocated_code;
        for (sp, ep, hp, _) in &mut out_exc_table {
            *sp = map[*sp as usize] as u16;
            *ep = map[*ep as usize] as u16;
            *hp = map[*hp as usize] as u16;
        }
        if let Some(frames) = parsed_smt.as_mut() {
            relocate_smt_frames(frames, &map);
        }
        pc_map = Some(map);
    }

    // =========================================================================
    // ASM ClassReader.readCode() 访问序 Step C: LVT / LVTT
    // =========================================================================
    let mut out_lnt: Option<OutAttr> = None;
    let mut out_lvt: Option<OutAttr> = None;
    let mut out_lvtt: Option<OutAttr> = None;
    let mut out_smt: Option<OutAttr> = None;
    let mut out_rvta: Option<OutAttr> = None;
    let mut out_rita: Option<OutAttr> = None;

    // 预解析 LVTT 到 map((sp, ln, slot) -> orig_sig_idx) 以便与 LVT 按 ASM visitLocalVariable 顺序同步 intern
    let mut lvtt_map: HashMap<(u16, u16, u16), u16> = HashMap::new();
    if let Some((_, lvtt_bytes)) = raw_sub_attrs
        .iter()
        .find(|(n, _)| n == "LocalVariableTypeTable")
    {
        let mut lp = 0usize;
        let cnt = ru16(lvtt_bytes, &mut lp)? as usize;
        for _ in 0..cnt {
            let sp = ru16(lvtt_bytes, &mut lp)?;
            let ln = ru16(lvtt_bytes, &mut lp)?;
            let _ni = ru16(lvtt_bytes, &mut lp)?;
            let si = ru16(lvtt_bytes, &mut lp)?;
            let slot = ru16(lvtt_bytes, &mut lp)?;
            lvtt_map.insert((sp, ln, slot), si);
        }
    }

    if let Some((_, lvt_bytes)) = raw_sub_attrs
        .iter()
        .find(|(n, _)| n == "LocalVariableTable")
    {
        let mut lp = 0usize;
        let cnt = ru16(lvt_bytes, &mut lp)? as usize;
        let mut lvt_d = Vec::with_capacity(2 + cnt * 10);
        wu16(&mut lvt_d, cnt as u16);
        let mut lvtt_entries: Vec<(u16, u16, u16, u16, u16)> = Vec::new();
        for _ in 0..cnt {
            let sp = ru16(lvt_bytes, &mut lp)?;
            let ln = ru16(lvt_bytes, &mut lp)?;
            let ni = ru16(lvt_bytes, &mut lp)?;
            let di = ru16(lvt_bytes, &mut lp)?;
            let slot = ru16(lvt_bytes, &mut lp)?;
            let orig_name = sym.get_utf8(ni).unwrap_or_default().to_string();
            let orig_desc = sym.get_utf8(di).unwrap_or_default().to_string();
            let new_name = if sp == 0 {
                param_slot_map
                    .get(&slot)
                    .cloned()
                    .unwrap_or(orig_name)
            } else {
                orig_name
            };
            // ASM MethodWriter.visitLocalVariable: 先 intern LVTT (name + signature)，再 intern LVT (name + descriptor)
            if let Some(&si) = lvtt_map.get(&(sp, ln, slot)) {
                let orig_sig = sym.get_utf8(si).unwrap_or_default().to_string();
                let new_sig = remap_signature(&orig_sig, mappings);
                let new_ni_sig = sym.add_utf8(&new_name);
                let new_si = sym.add_utf8(&new_sig);
                let (out_sp_t, out_ln_t) = if let Some(ref map) = pc_map {
                    let nsp = map[sp as usize];
                    let nep = map[(sp as usize + ln as usize).min(map.len() - 1)];
                    (nsp as u16, (nep.saturating_sub(nsp)) as u16)
                } else {
                    (sp, ln)
                };
                lvtt_entries.push((out_sp_t, out_ln_t, new_ni_sig, new_si, slot));
            }
            let new_desc = mappings.map_descriptor(&orig_desc);
            let new_ni = sym.add_utf8(&new_name);
            let new_di = sym.add_utf8(&new_desc);
            let (out_sp, out_ln) = if let Some(ref map) = pc_map {
                let nsp = map[sp as usize];
                let nep = map[(sp as usize + ln as usize).min(map.len() - 1)];
                (nsp as u16, (nep.saturating_sub(nsp)) as u16)
            } else {
                (sp, ln)
            };
            wu16(&mut lvt_d, out_sp);
            wu16(&mut lvt_d, out_ln);
            wu16(&mut lvt_d, new_ni);
            wu16(&mut lvt_d, new_di);
            wu16(&mut lvt_d, slot);
        }
        out_lvt = Some(OutAttr::new(sym, "LocalVariableTable", lvt_d));
        if !lvtt_entries.is_empty() {
            let mut lvtt_d = Vec::with_capacity(2 + lvtt_entries.len() * 10);
            wu16(&mut lvtt_d, lvtt_entries.len() as u16);
            for (sp, ln, ni, si, slot) in lvtt_entries {
                wu16(&mut lvtt_d, sp);
                wu16(&mut lvtt_d, ln);
                wu16(&mut lvtt_d, ni);
                wu16(&mut lvtt_d, si);
                wu16(&mut lvtt_d, slot);
            }
            out_lvtt = Some(OutAttr::new(sym, "LocalVariableTypeTable", lvtt_d));
        }
    }

    if let Some((_, lnt_bytes)) = raw_sub_attrs.iter().find(|(n, _)| n == "LineNumberTable") {
        let lnt_data = if let Some(ref map) = pc_map {
            let mut lp = 0usize;
            let cnt = ru16(lnt_bytes, &mut lp)? as usize;
            let mut d = Vec::with_capacity(2 + cnt * 4);
            wu16(&mut d, cnt as u16);
            for _ in 0..cnt {
                let sp = ru16(lnt_bytes, &mut lp)? as usize;
                let line = ru16(lnt_bytes, &mut lp)?;
                wu16(&mut d, map[sp.min(map.len() - 1)] as u16);
                wu16(&mut d, line);
            }
            d
        } else {
            lnt_bytes.to_vec()
        };
        out_lnt = Some(OutAttr::new(sym, "LineNumberTable", lnt_data));
    }

    if let Some(frames) = parsed_smt {
        let smt_data = serialize_stack_map_table(&frames);
        out_smt = Some(OutAttr::new(sym, "StackMapTable", smt_data));
    }

    for (aname, adata) in &raw_sub_attrs {
        match aname.as_str() {
            "RuntimeVisibleTypeAnnotations" => {
                let rd = remap_type_annotations_attr_with_pc(
                    adata,
                    sym,
                    mappings,
                    hierarchy,
                    pc_map.as_deref(),
                )?;
                out_rvta = Some(OutAttr::new(sym, "RuntimeVisibleTypeAnnotations", rd));
            }
            "RuntimeInvisibleTypeAnnotations" => {
                let rd = remap_type_annotations_attr_with_pc(
                    adata,
                    sym,
                    mappings,
                    hierarchy,
                    pc_map.as_deref(),
                )?;
                out_rita = Some(OutAttr::new(sym, "RuntimeInvisibleTypeAnnotations", rd));
            }
            _ => {}
        }
    }

    // 序列化 Code 属性（ASM MethodWriter 顺序：LineNumberTable, LocalVariableTable, LocalVariableTypeTable, StackMapTable, RVTA, RITA）
    let mut out = Vec::with_capacity(data.len() + 64);
    wu16(&mut out, max_stack);
    wu16(&mut out, max_locals);
    wu32(&mut out, new_code.len() as u32);
    out.extend_from_slice(&new_code);
    wu16(&mut out, out_exc_table.len() as u16);
    for (sp, ep, hp, ct) in out_exc_table {
        wu16(&mut out, sp);
        wu16(&mut out, ep);
        wu16(&mut out, hp);
        wu16(&mut out, ct);
    }
    if sym.fresh_cp {
        // ClassWriter(0) MethodWriter.getSize() / put() order: SMT, LNT, LVT, LVTT, RVTA, RITA
        let mut sub_out = Vec::new();
        for opt in [out_smt, out_lnt, out_lvt, out_lvtt, out_rvta, out_rita] {
            if let Some(a) = opt {
                sub_out.push(a);
            }
        }
        Ok((out, sub_out))
    } else {
        let mut sub_out = Vec::new();
        for opt in [out_smt, out_lnt, out_lvt, out_lvtt, out_rvta, out_rita] {
            if let Some(a) = opt {
                sub_out.push(a);
            }
        }
        write_out_attrs(&mut out, &sub_out);
        Ok((out, Vec::new()))
    }
}

fn remap_class_cp_index(idx: u16, sym: &mut SymbolTable, mappings: &MappingSet) -> u16 {
    let Some(name) = sym.get_class_name(idx).map(|s| s.to_string()) else {
        return idx;
    };
    let mapped = map_class_or_array(&name, mappings);
    sym.add_class(&mapped)
}

fn remap_fieldref_cp_index(
    idx: u16,
    sym: &mut SymbolTable,
    mappings: &MappingSet,
    hierarchy: &ClassHierarchy,
) -> u16 {
    let Some(CpEntry::Fieldref(ci, nat)) = sym.orig_entry(idx).cloned() else {
        return idx;
    };
    let owner = sym.get_class_name(ci).unwrap_or_default().to_string();
    let (name, desc) = sym
        .get_nat(nat)
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .unwrap_or_default();
    let mapped_owner = map_class_or_array(&owner, mappings);
    let mapped_name = hierarchy
        .resolve_field(mappings, &owner, &name)
        .unwrap_or(&name)
        .to_string();
    let mapped_desc = mappings.map_descriptor(&desc);
    sym.add_fieldref(&mapped_owner, &mapped_name, &mapped_desc)
}

fn remap_methodref_cp_index(
    idx: u16,
    sym: &mut SymbolTable,
    mappings: &MappingSet,
    hierarchy: &ClassHierarchy,
) -> u16 {
    let (ci, nat, is_itf) = match sym.orig_entry(idx).cloned() {
        Some(CpEntry::Methodref(ci, nat)) => (ci, nat, false),
        Some(CpEntry::InterfaceMethodref(ci, nat)) => (ci, nat, true),
        _ => return idx,
    };
    let owner = sym.get_class_name(ci).unwrap_or_default().to_string();
    let (name, desc) = sym
        .get_nat(nat)
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .unwrap_or_default();
    let mapped_owner = map_class_or_array(&owner, mappings);
    let mapped_name = hierarchy
        .resolve_method(mappings, &owner, &name, &desc)
        .unwrap_or(&name)
        .to_string();
    let mapped_desc = mappings.map_descriptor(&desc);
    sym.add_methodref(&mapped_owner, &mapped_name, &mapped_desc, is_itf)
}

fn remap_ldc_cp_index(
    idx: u16,
    sym: &mut SymbolTable,
    mappings: &MappingSet,
    hierarchy: &ClassHierarchy,
) -> u16 {
    match sym.orig_entry(idx).cloned() {
        Some(CpEntry::Class(_)) => remap_class_cp_index(idx, sym, mappings),
        Some(CpEntry::MethodType(di)) => {
            let desc = sym.get_utf8(di).unwrap_or_default().to_string();
            let mapped = mappings.map_descriptor(&desc);
            sym.add_method_type(&mapped)
        }
        Some(CpEntry::MethodHandle(kind, ref_idx)) => {
            remap_method_handle(kind, ref_idx, sym, mappings, hierarchy)
        }
        Some(CpEntry::Dynamic(bsm_idx, nat_idx)) => {
            remap_condy(bsm_idx, nat_idx, sym, mappings, hierarchy)
        }
        _ => sym.copy_cp_const(idx),
    }
}

fn remap_method_handle(
    kind: u8,
    ref_idx: u16,
    sym: &mut SymbolTable,
    mappings: &MappingSet,
    hierarchy: &ClassHierarchy,
) -> u16 {
    match sym.orig_entry(ref_idx).cloned() {
        Some(CpEntry::Fieldref(ci, nat)) => {
            let owner = sym.get_class_name(ci).unwrap_or_default().to_string();
            let (name, desc) = sym
                .get_nat(nat)
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .unwrap_or_default();
            let mapped_owner = map_class_or_array(&owner, mappings);
            let mapped_name = hierarchy
                .resolve_field(mappings, &owner, &name)
                .unwrap_or(&name)
                .to_string();
            let mapped_desc = mappings.map_descriptor(&desc);
            sym.add_method_handle(kind, &mapped_owner, &mapped_name, &mapped_desc, false)
        }
        Some(CpEntry::Methodref(ci, nat)) => {
            let owner = sym.get_class_name(ci).unwrap_or_default().to_string();
            let (name, desc) = sym
                .get_nat(nat)
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .unwrap_or_default();
            let mapped_owner = map_class_or_array(&owner, mappings);
            let mapped_name = hierarchy
                .resolve_method(mappings, &owner, &name, &desc)
                .unwrap_or(&name)
                .to_string();
            let mapped_desc = mappings.map_descriptor(&desc);
            sym.add_method_handle(kind, &mapped_owner, &mapped_name, &mapped_desc, false)
        }
        Some(CpEntry::InterfaceMethodref(ci, nat)) => {
            let owner = sym.get_class_name(ci).unwrap_or_default().to_string();
            let (name, desc) = sym
                .get_nat(nat)
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .unwrap_or_default();
            let mapped_owner = map_class_or_array(&owner, mappings);
            let mapped_name = hierarchy
                .resolve_method(mappings, &owner, &name, &desc)
                .unwrap_or(&name)
                .to_string();
            let mapped_desc = mappings.map_descriptor(&desc);
            sym.add_method_handle(kind, &mapped_owner, &mapped_name, &mapped_desc, true)
        }
        _ => sym.intern(CpEntry::MethodHandle(kind, ref_idx)),
    }
}

fn remap_indy_cp_index(
    idx: u16,
    sym: &mut SymbolTable,
    mappings: &MappingSet,
    hierarchy: &ClassHierarchy,
) -> u16 {
    let Some(CpEntry::InvokeDynamic(bsm_idx, nat_idx)) = sym.orig_entry(idx).cloned()
    else {
        return idx;
    };
    let (indy_name, indy_desc) = sym
        .get_nat(nat_idx)
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .unwrap_or_default();
    let Some((bsm_h, bsm_args)) = sym.orig_bsm(bsm_idx).cloned() else {
        return idx;
    };

    // 检查 BSM handle 目标
    let (bsm_owner, bsm_name) = get_mh_owner_name(sym, bsm_h);

    // 1. ASM 9 SymbolTable.addBootstrapMethod 先 intern bsm_args 再 intern bsm_h；ASM 6 相反
    let new_bsm_h_early = if sym.asm6_mode {
        Some(match sym.orig_entry(bsm_h).cloned() {
            Some(CpEntry::MethodHandle(k, r)) => remap_method_handle(k, r, sym, mappings, hierarchy),
            _ => bsm_h,
        })
    } else {
        None
    };

    let mut new_bsm_args = Vec::with_capacity(bsm_args.len());
    // FART 0.1.x (fresh_cp=false, ASM 9.2 ClassWriter(cr, 0)) 不重映射 ObjectMethods.bootstrap 的字段名字符串参数；
    // FART 1.x / NeoForge AutoRenamingTool (fresh_cp=true, !asm6_mode) 才重映射 bsm_args[1]。
    if sym.fresh_cp && !sym.asm6_mode && bsm_owner == "java/lang/runtime/ObjectMethods" && bsm_name == "bootstrap" && bsm_args.len() >= 2 {
        // Record ObjectMethods.bootstrap(Lookup, String, TypeDescriptor, Class recordClass, String fieldNames, MethodHandle... getters)
        let record_obf = sym
            .get_class_name(bsm_args[0])
            .unwrap_or_default()
            .to_string();
        new_bsm_args.push(remap_class_cp_index(bsm_args[0], sym, mappings));
        // bsm_args[1] 是分号分隔的字段名字符串；优先从 bsm_args[2..] 的 GETFIELD MethodHandle 读取真实混淆字段名再映射，
        // 避免原版已含未混淆字段名（如 r;g;b）时被同名混淆字段（如 b->renderType, g->lightCoords）二次误映射。
        let new_names_arg = match sym.orig_entry(bsm_args[1]).cloned() {
            Some(CpEntry::String(ui)) => {
                let raw = sym.get_utf8(ui).unwrap_or_default().to_string();
                if raw.is_empty() {
                    sym.add_string("")
                } else {
                    let raw_parts: Vec<&str> = raw.split(';').collect();
                    let getter_handles = &bsm_args[2..];
                    let mapped_fields: Vec<String> = if getter_handles.len() == raw_parts.len() {
                        getter_handles
                            .iter()
                            .zip(raw_parts.iter())
                            .map(|(&gh, &fallback)| {
                                if let Some(CpEntry::MethodHandle(_, ref_idx)) = sym.orig_entry(gh) {
                                    if let Some(CpEntry::Fieldref(ci, nat)) = sym.orig_entry(*ref_idx) {
                                        let owner = sym.get_class_name(*ci).unwrap_or(&record_obf);
                                        if let Some((fname, _)) = sym.get_nat(*nat) {
                                            return hierarchy
                                                .resolve_field(mappings, owner, fname)
                                                .unwrap_or(fname)
                                                .to_string();
                                        }
                                    }
                                }
                                hierarchy
                                    .resolve_field(mappings, &record_obf, fallback)
                                    .unwrap_or(fallback)
                                    .to_string()
                            })
                            .collect()
                    } else {
                        raw_parts
                            .iter()
                            .map(|f| {
                                hierarchy
                                    .resolve_field(mappings, &record_obf, f)
                                    .unwrap_or(f)
                                    .to_string()
                            })
                            .collect()
                    };
                    let joined = mapped_fields.join(";");
                    sym.add_string(&joined)
                }
            }
            _ => bsm_args[1],
        };
        new_bsm_args.push(new_names_arg);
        for &arg in &bsm_args[2..] {
            new_bsm_args.push(remap_ldc_cp_index(arg, sym, mappings, hierarchy));
        }
    } else {
        for &arg in &bsm_args {
            new_bsm_args.push(remap_ldc_cp_index(arg, sym, mappings, hierarchy));
        }
    }

    // 2. 映射 InvokeDynamic 的方法名（LambdaMetafactory 时解析函数式接口 SAM 方法名）与描述符
    let mapped_indy_name = if bsm_owner == "java/lang/invoke/LambdaMetafactory" {
        if let (Some(iface), Some(sam_desc)) = (
            extract_return_class(&indy_desc),
            bsm_args.first().and_then(|&a| match sym.orig_entry(a) {
                Some(CpEntry::MethodType(di)) => sym.get_utf8(*di).map(|s| s.to_string()),
                _ => None,
            }),
        ) {
            hierarchy
                .resolve_method(mappings, &iface, &indy_name, &sam_desc)
                .unwrap_or(&indy_name)
                .to_string()
        } else {
            indy_name
        }
    } else {
        indy_name
    };
    let mapped_indy_desc = mappings.map_descriptor(&indy_desc);

    let new_bsm_h = match new_bsm_h_early {
        Some(h) => h,
        None => match sym.orig_entry(bsm_h).cloned() {
            Some(CpEntry::MethodHandle(k, r)) => remap_method_handle(k, r, sym, mappings, hierarchy),
            _ => bsm_h,
        },
    };
    sym.add_invoke_dynamic(&mapped_indy_name, &mapped_indy_desc, new_bsm_h, new_bsm_args)
}

fn remap_condy(
    bsm_idx: u16,
    nat_idx: u16,
    sym: &mut SymbolTable,
    mappings: &MappingSet,
    hierarchy: &ClassHierarchy,
) -> u16 {
    let (name, desc) = sym
        .get_nat(nat_idx)
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .unwrap_or_default();
    let Some((bsm_h, bsm_args)) = sym.orig_bsm(bsm_idx).cloned() else {
        return sym.intern(CpEntry::Dynamic(bsm_idx, nat_idx));
    };
    let new_bsm_args: Vec<u16> = bsm_args
        .iter()
        .map(|&a| remap_ldc_cp_index(a, sym, mappings, hierarchy))
        .collect();
    let new_bsm_h = match sym.orig_entry(bsm_h).cloned() {
        Some(CpEntry::MethodHandle(k, r)) => remap_method_handle(k, r, sym, mappings, hierarchy),
        _ => bsm_h,
    };
    let mapped_desc = mappings.map_descriptor(&desc);
    sym.add_dynamic(&name, &mapped_desc, new_bsm_h, new_bsm_args)
}

fn get_mh_owner_name(sym: &SymbolTable, mh_idx: u16) -> (String, String) {
    let Some(CpEntry::MethodHandle(_, ref_idx)) = sym.orig_entry(mh_idx) else {
        return (String::new(), String::new());
    };
    let (ci, nat) = match sym.orig_entry(*ref_idx) {
        Some(CpEntry::Methodref(c, n))
        | Some(CpEntry::InterfaceMethodref(c, n))
        | Some(CpEntry::Fieldref(c, n)) => (*c, *n),
        _ => return (String::new(), String::new()),
    };
    let owner = sym.get_class_name(ci).unwrap_or_default().to_string();
    let name = sym
        .get_nat(nat)
        .map(|(n, _)| n.to_string())
        .unwrap_or_default();
    (owner, name)
}

fn extract_return_class(method_desc: &str) -> Option<String> {
    let ret = method_desc.split(')').nth(1)?;
    ret.strip_prefix('L')
        .and_then(|s| s.strip_suffix(';'))
        .map(|s| s.to_string())
}

// =========================================================================
// StackMapTable 解析、重映射、序列化
// =========================================================================

#[derive(Debug, Clone)]
enum VerificationType {
    Top,
    Integer,
    Float,
    Double,
    Long,
    Null,
    UninitializedThis,
    Object(u16),
    Uninitialized(u16),
}

#[derive(Debug, Clone)]
enum SmtFrame {
    Same(u8),
    SameLocals1StackItem(u8, VerificationType),
    SameLocals1StackItemExt(u16, VerificationType),
    Chop(u8, u16),
    SameExt(u16),
    Append(u8, u16, Vec<VerificationType>),
    Full(u16, Vec<VerificationType>, Vec<VerificationType>),
}

impl SmtFrame {
    fn offset_delta(&self) -> u16 {
        match *self {
            SmtFrame::Same(t) => t as u16,
            SmtFrame::SameLocals1StackItem(t, _) => (t - 64) as u16,
            SmtFrame::SameLocals1StackItemExt(d, _)
            | SmtFrame::Chop(_, d)
            | SmtFrame::SameExt(d)
            | SmtFrame::Append(_, d, _)
            | SmtFrame::Full(d, _, _) => d,
        }
    }
}

fn read_vtype(data: &[u8], p: &mut usize) -> Result<VerificationType> {
    let tag = ru8(data, p)?;
    Ok(match tag {
        0 => VerificationType::Top,
        1 => VerificationType::Integer,
        2 => VerificationType::Float,
        3 => VerificationType::Double,
        4 => VerificationType::Long,
        5 => VerificationType::Null,
        6 => VerificationType::UninitializedThis,
        7 => VerificationType::Object(ru16(data, p)?),
        8 => VerificationType::Uninitialized(ru16(data, p)?),
        other => {
            return Err(Error::Other(format!(
                "StackMapTable 未知 verification_type_info tag={other}"
            )));
        }
    })
}

fn write_vtype(out: &mut Vec<u8>, vt: &VerificationType) {
    match *vt {
        VerificationType::Top => out.push(0),
        VerificationType::Integer => out.push(1),
        VerificationType::Float => out.push(2),
        VerificationType::Double => out.push(3),
        VerificationType::Long => out.push(4),
        VerificationType::Null => out.push(5),
        VerificationType::UninitializedThis => out.push(6),
        VerificationType::Object(ci) => {
            out.push(7);
            wu16(out, ci);
        }
        VerificationType::Uninitialized(off) => {
            out.push(8);
            wu16(out, off);
        }
    }
}

fn parse_stack_map_table(data: &[u8]) -> Result<Vec<SmtFrame>> {
    let mut p = 0usize;
    let cnt = ru16(data, &mut p)? as usize;
    let mut frames = Vec::with_capacity(cnt);
    for _ in 0..cnt {
        let ft = ru8(data, &mut p)?;
        let f = match ft {
            0..=63 => SmtFrame::Same(ft),
            64..=127 => SmtFrame::SameLocals1StackItem(ft, read_vtype(data, &mut p)?),
            247 => {
                let d = ru16(data, &mut p)?;
                let vt = read_vtype(data, &mut p)?;
                SmtFrame::SameLocals1StackItemExt(d, vt)
            }
            248..=250 => SmtFrame::Chop(ft, ru16(data, &mut p)?),
            251 => SmtFrame::SameExt(ru16(data, &mut p)?),
            252..=254 => {
                let d = ru16(data, &mut p)?;
                let k = (ft - 251) as usize;
                let mut locals = Vec::with_capacity(k);
                for _ in 0..k {
                    locals.push(read_vtype(data, &mut p)?);
                }
                SmtFrame::Append(ft, d, locals)
            }
            255 => {
                let d = ru16(data, &mut p)?;
                let nl = ru16(data, &mut p)? as usize;
                let mut locals = Vec::with_capacity(nl);
                for _ in 0..nl {
                    locals.push(read_vtype(data, &mut p)?);
                }
                let ns = ru16(data, &mut p)? as usize;
                let mut stack = Vec::with_capacity(ns);
                for _ in 0..ns {
                    stack.push(read_vtype(data, &mut p)?);
                }
                SmtFrame::Full(d, locals, stack)
            }
            other => {
                return Err(Error::Other(format!(
                    "StackMapTable 未知 frame_type={other}"
                )));
            }
        };
        frames.push(f);
    }
    Ok(frames)
}

fn remap_vtype(vt: &mut VerificationType, sym: &mut SymbolTable, mappings: &MappingSet) {
    if let VerificationType::Object(ci) = vt {
        *ci = remap_class_cp_index(*ci, sym, mappings);
    }
}

fn remap_smt_frame(frame: &mut SmtFrame, sym: &mut SymbolTable, mappings: &MappingSet) {
    match frame {
        SmtFrame::Same(_) | SmtFrame::Chop(_, _) | SmtFrame::SameExt(_) => {}
        SmtFrame::SameLocals1StackItem(_, vt) | SmtFrame::SameLocals1StackItemExt(_, vt) => {
            remap_vtype(vt, sym, mappings);
        }
        SmtFrame::Append(_, _, locals) => {
            for vt in locals {
                remap_vtype(vt, sym, mappings);
            }
        }
        SmtFrame::Full(_, locals, stack) => {
            for vt in locals {
                remap_vtype(vt, sym, mappings);
            }
            for vt in stack {
                remap_vtype(vt, sym, mappings);
            }
        }
    }
}

fn serialize_stack_map_table(frames: &[SmtFrame]) -> Vec<u8> {
    let mut out = Vec::with_capacity(2 + frames.len() * 8);
    wu16(&mut out, frames.len() as u16);
    for f in frames {
        match f {
            SmtFrame::Same(t) => out.push(*t),
            SmtFrame::SameLocals1StackItem(t, vt) => {
                out.push(*t);
                write_vtype(&mut out, vt);
            }
            SmtFrame::SameLocals1StackItemExt(d, vt) => {
                out.push(247);
                wu16(&mut out, *d);
                write_vtype(&mut out, vt);
            }
            SmtFrame::Chop(t, d) => {
                out.push(*t);
                wu16(&mut out, *d);
            }
            SmtFrame::SameExt(d) => {
                out.push(251);
                wu16(&mut out, *d);
            }
            SmtFrame::Append(t, d, locals) => {
                out.push(*t);
                wu16(&mut out, *d);
                for vt in locals {
                    write_vtype(&mut out, vt);
                }
            }
            SmtFrame::Full(d, locals, stack) => {
                out.push(255);
                wu16(&mut out, *d);
                wu16(&mut out, locals.len() as u16);
                for vt in locals {
                    write_vtype(&mut out, vt);
                }
                wu16(&mut out, stack.len() as u16);
                for vt in stack {
                    write_vtype(&mut out, vt);
                }
            }
        }
    }
    out
}

// =========================================================================
// Annotations 重映射
// =========================================================================

fn remap_annotations_attr(
    data: &[u8],
    sym: &mut SymbolTable,
    mappings: &MappingSet,
    hierarchy: &ClassHierarchy,
) -> Result<Vec<u8>> {
    let mut p = 0usize;
    let cnt = ru16(data, &mut p)?;
    let mut out = Vec::with_capacity(data.len() + 16);
    wu16(&mut out, cnt);
    for _ in 0..cnt {
        remap_annotation(data, &mut p, &mut out, sym, mappings, hierarchy)?;
    }
    Ok(out)
}

/// 计算 `--ann-fix` (`ParameterAnnotationFixer`) 对 `<init>` 参数注解的左移量：
/// - 枚举构造函数 `(Ljava/lang/String;I...)` 且 `ann_count == total_params - 2` -> 左移 2
/// - 非静态内部类构造函数 `(L<outer>;...)` 且 `ann_count == total_params - 1` -> 左移 1
fn compute_param_ann_shift(
    class_access: u16,
    method_name: &str,
    method_desc: &str,
    non_static_outer: Option<&str>,
    ann_num_params: u8,
) -> usize {
    if method_name != "<init>" {
        return 0;
    }
    let total_params = compute_param_lvt_slots(true, method_desc).len();
    if (class_access & 0x4000) != 0
        && method_desc.starts_with("(Ljava/lang/String;I")
        && (ann_num_params as usize) + 2 == total_params
    {
        return 2;
    }
    if let Some(outer) = non_static_outer {
        let prefix = format!("(L{outer};");
        if method_desc.starts_with(&prefix) && (ann_num_params as usize) + 1 == total_params {
            return 1;
        }
    }
    0
}

fn remap_param_annotations_attr(
    data: &[u8],
    shift: usize,
    sym: &mut SymbolTable,
    mappings: &MappingSet,
    hierarchy: &ClassHierarchy,
) -> Result<Option<Vec<u8>>> {
    let mut p = 0usize;
    let num_params = ru8(data, &mut p)? as usize;
    let mut per_param: Vec<Vec<u8>> = vec![Vec::new(); num_params];
    let mut per_param_cnt: Vec<u16> = vec![0; num_params];

    for i in 0..num_params {
        let cnt = ru16(data, &mut p)?;
        let mut buf = Vec::new();
        for _ in 0..cnt {
            if i < shift {
                // 丢弃落在 synthetic 前缀上的注解（但仍须消费输入流）
                let mut sink = Vec::new();
                remap_annotation(data, &mut p, &mut sink, sym, mappings, hierarchy)?;
            } else {
                remap_annotation(data, &mut p, &mut buf, sym, mappings, hierarchy)?;
            }
        }
        if i >= shift {
            let dst = i - shift;
            per_param_cnt[dst] = cnt;
            per_param[dst] = buf;
        }
    }

    if per_param_cnt.iter().all(|&c| c == 0) {
        return Ok(None);
    }

    let mut out = Vec::with_capacity(data.len() + 16);
    out.push(num_params as u8);
    for i in 0..num_params {
        wu16(&mut out, per_param_cnt[i]);
        out.extend_from_slice(&per_param[i]);
    }
    Ok(Some(out))
}

fn remap_type_annotations_attr(
    data: &[u8],
    sym: &mut SymbolTable,
    mappings: &MappingSet,
    hierarchy: &ClassHierarchy,
) -> Result<Vec<u8>> {
    remap_type_annotations_attr_with_pc(data, sym, mappings, hierarchy, None)
}

fn remap_type_annotations_attr_with_pc(
    data: &[u8],
    sym: &mut SymbolTable,
    mappings: &MappingSet,
    hierarchy: &ClassHierarchy,
    pc_map: Option<&[usize]>,
) -> Result<Vec<u8>> {
    let mut p = 0usize;
    let cnt = ru16(data, &mut p)?;
    let mut out = Vec::with_capacity(data.len() + 16);
    wu16(&mut out, cnt);
    for _ in 0..cnt {
        let target_type = ru8(data, &mut p)?;
        out.push(target_type);
        let ti_len = match target_type {
            0x00 | 0x01 | 0x16 => 1,
            0x10 | 0x11 | 0x12 | 0x17 | 0x42 => 2,
            0x13 | 0x14 | 0x15 => 0,
            0x40 | 0x41 => {
                let tbl_len = ru16(data, &mut p)? as usize;
                wu16(&mut out, tbl_len as u16);
                for _ in 0..tbl_len {
                    let sp = ru16(data, &mut p)? as usize;
                    let len = ru16(data, &mut p)? as usize;
                    let idx = ru16(data, &mut p)?;
                    if let Some(map) = pc_map {
                        let new_sp = map[sp.min(map.len() - 1)];
                        let new_ep = map[(sp + len).min(map.len() - 1)];
                        wu16(&mut out, new_sp as u16);
                        wu16(&mut out, new_ep.saturating_sub(new_sp) as u16);
                    } else {
                        wu16(&mut out, sp as u16);
                        wu16(&mut out, len as u16);
                    }
                    wu16(&mut out, idx);
                }
                0
            }
            0x43..=0x46 => {
                let off = ru16(data, &mut p)? as usize;
                if let Some(map) = pc_map {
                    wu16(&mut out, map[off.min(map.len() - 1)] as u16);
                } else {
                    wu16(&mut out, off as u16);
                }
                0
            }
            0x47..=0x4B => {
                let off = ru16(data, &mut p)? as usize;
                let ta = ru8(data, &mut p)?;
                if let Some(map) = pc_map {
                    wu16(&mut out, map[off.min(map.len() - 1)] as u16);
                } else {
                    wu16(&mut out, off as u16);
                }
                out.push(ta);
                0
            }
            _ => 0,
        };
        if ti_len > 0 {
            out.extend_from_slice(&data[p..p + ti_len]);
            p += ti_len;
        }
        let path_len = ru8(data, &mut p)? as usize;
        out.push(path_len as u8);
        out.extend_from_slice(&data[p..p + path_len * 2]);
        p += path_len * 2;
        remap_annotation(data, &mut p, &mut out, sym, mappings, hierarchy)?;
    }
    Ok(out)
}

fn remap_annotation(
    data: &[u8],
    p: &mut usize,
    out: &mut Vec<u8>,
    sym: &mut SymbolTable,
    mappings: &MappingSet,
    hierarchy: &ClassHierarchy,
) -> Result<()> {
    let type_idx = ru16(data, p)?;
    let orig_desc = sym.get_utf8(type_idx).unwrap_or_default().to_string();
    let new_desc = mappings.map_descriptor(&orig_desc);
    let new_ti = sym.add_utf8(&new_desc);
    wu16(out, new_ti);

    let ann_owner = orig_desc
        .strip_prefix('L')
        .and_then(|s| s.strip_suffix(';'));
    let pairs = ru16(data, p)?;
    wu16(out, pairs);
    for _ in 0..pairs {
        let name_idx = ru16(data, p)?;
        let orig_elem = sym.get_utf8(name_idx).unwrap_or_default().to_string();
        let mapped_elem = ann_owner
            .and_then(|owner| mappings.methods.get(owner))
            .and_then(|m| {
                m.iter()
                    .find(|((mn, md), _)| mn == &orig_elem && md.starts_with("()"))
                    .map(|(_, mapped)| mapped.as_str())
            });
        let out_name_idx = if let Some(mapped) = mapped_elem {
            sym.add_utf8(mapped)
        } else {
            sym.copy_cp_const(name_idx)
        };
        wu16(out, out_name_idx);
        remap_element_value(data, p, out, sym, mappings, hierarchy)?;
    }
    Ok(())
}

fn remap_element_value(
    data: &[u8],
    p: &mut usize,
    out: &mut Vec<u8>,
    sym: &mut SymbolTable,
    mappings: &MappingSet,
    hierarchy: &ClassHierarchy,
) -> Result<()> {
    let tag = ru8(data, p)?;
    out.push(tag);
    match tag {
        b'B' | b'C' | b'D' | b'F' | b'I' | b'J' | b'S' | b'Z' | b's' => {
            let ci = ru16(data, p)?;
            wu16(out, sym.copy_cp_const(ci));
        }
        b'e' => {
            let ti = ru16(data, p)?;
            let ci = ru16(data, p)?;
            let orig_desc = sym.get_utf8(ti).unwrap_or_default().to_string();
            let orig_const = sym.get_utf8(ci).unwrap_or_default().to_string();
            let new_desc = mappings.map_descriptor(&orig_desc);
            let enum_obf = orig_desc
                .strip_prefix('L')
                .and_then(|s| s.strip_suffix(';'))
                .unwrap_or(&orig_desc);
            let new_const = hierarchy
                .resolve_field(mappings, enum_obf, &orig_const)
                .unwrap_or(&orig_const)
                .to_string();
            wu16(out, sym.add_utf8(&new_desc));
            wu16(out, sym.add_utf8(&new_const));
        }
        b'c' => {
            let ci = ru16(data, p)?;
            let orig_desc = sym.get_utf8(ci).unwrap_or_default().to_string();
            let new_desc = mappings.map_descriptor(&orig_desc);
            wu16(out, sym.add_utf8(&new_desc));
        }
        b'@' => {
            remap_annotation(data, p, out, sym, mappings, hierarchy)?;
        }
        b'[' => {
            let cnt = ru16(data, p)?;
            wu16(out, cnt);
            for _ in 0..cnt {
                remap_element_value(data, p, out, sym, mappings, hierarchy)?;
            }
        }
        other => {
            return Err(Error::Other(format!(
                "class_renamer 未知 annotation element_value tag={other}"
            )));
        }
    }
    Ok(())
}

// =========================================================================
// 字符串 / 签名 / 内部类名辅助函数
// =========================================================================

fn map_class_or_array(name: &str, mappings: &MappingSet) -> String {
    if name.starts_with('[') {
        mappings.map_descriptor(name)
    } else {
        mappings.map_class(name).to_string()
    }
}

fn map_inner_class_name(inner_obf: &str, inner_mapped: &str, orig_inner_name: &str) -> String {
    if inner_obf == inner_mapped {
        return orig_inner_name.to_string();
    }
    if let Some((_, tail)) = inner_mapped.rsplit_once('$') {
        let trimmed = tail.trim_start_matches(|c: char| c.is_ascii_digit());
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
        return tail.to_string();
    }
    orig_inner_name.to_string()
}

/// 映射 JVM 泛型 Signature 字符串（支持 `Lpkg/Outer<T>.Inner<U>;` 嵌套内部类形式）。
fn remap_signature(sig: &str, mappings: &MappingSet) -> String {
    let mut out = String::with_capacity(sig.len() + 32);
    let bytes = sig.as_bytes();
    let mut i = 0usize;
    // Some(obf_class) for 'L...;' class types, None for 'T...;' type variables
    let mut stack: Vec<Option<String>> = Vec::new();
    let mut in_formal_type_params = false;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'<' && i == 0 {
            // FormalTypeParameters header: <T:LBound;U::LBound;>
            in_formal_type_params = true;
            out.push('<');
            i += 1;
            // Skip first type param identifier up to ':'
            while i < bytes.len() && bytes[i] != b':' {
                out.push(bytes[i] as char);
                i += 1;
            }
        } else if b == b'L' {
            out.push('L');
            i += 1;
            let start = i;
            while i < bytes.len()
                && bytes[i] != b';'
                && bytes[i] != b'<'
                && bytes[i] != b'.'
            {
                i += 1;
            }
            let cls = &sig[start..i];
            let mapped = mappings.map_class(cls);
            out.push_str(mapped);
            stack.push(Some(cls.to_string()));
        } else if b == b'T' {
            // TypeVariableSignature: T<ident>;
            out.push('T');
            i += 1;
            while i < bytes.len() && bytes[i] != b';' {
                out.push(bytes[i] as char);
                i += 1;
            }
            stack.push(None);
        } else if b == b'.' {
            out.push('.');
            i += 1;
            let start = i;
            while i < bytes.len()
                && bytes[i] != b';'
                && bytes[i] != b'<'
                && bytes[i] != b'.'
            {
                i += 1;
            }
            let inner_simple = &sig[start..i];
            if let Some(Some(outer_obf)) = stack.last().cloned() {
                let full_obf = format!("{outer_obf}${inner_simple}");
                let mapped_full = mappings.map_class(&full_obf);
                let mapped_simple = mapped_full
                    .rsplit_once('$')
                    .map(|(_, s)| s)
                    .unwrap_or(inner_simple);
                out.push_str(mapped_simple);
                if let Some(last) = stack.last_mut() {
                    *last = Some(full_obf);
                }
            } else {
                out.push_str(inner_simple);
            }
        } else if b == b';' {
            out.push(';');
            stack.pop();
            i += 1;
            // Inside FormalTypeParameters at top-level (stack empty), next token before '>' or ':' is another TypeParam ident
            if in_formal_type_params && stack.is_empty() && i < bytes.len() {
                if bytes[i] == b'>' {
                    in_formal_type_params = false;
                } else if bytes[i] != b':' {
                    while i < bytes.len() && bytes[i] != b':' && bytes[i] != b'>' {
                        out.push(bytes[i] as char);
                        i += 1;
                    }
                }
            }
        } else {
            if b == b'>' && in_formal_type_params && stack.is_empty() {
                in_formal_type_params = false;
            }
            out.push(b as char);
            i += 1;
        }
    }
    out
}

/// 将 `widened_ldcs` 中的 `ldc` (0x12) 宽化为 `ldc_w` (0x13)，并重算所有指令偏移、分支目标与 switch 对齐填充。
fn widen_ldc_instructions(code: &[u8], widened_ldcs: &HashMap<usize, u16>) -> (Vec<u8>, Vec<usize>) {
    // Pass 1: 解码每条指令的 (orig_pc, orig_len)
    let mut instrs: Vec<(usize, usize)> = Vec::new();
    let mut pc = 0usize;
    while pc < code.len() {
        let op = code[pc];
        let len = match op {
            0xaa => {
                let pad = (4 - ((pc + 1) % 4)) % 4;
                let base = pc + 1 + pad;
                let low = i32::from_be_bytes([code[base + 4], code[base + 5], code[base + 6], code[base + 7]]);
                let high = i32::from_be_bytes([code[base + 8], code[base + 9], code[base + 10], code[base + 11]]);
                let count = (high - low + 1).max(0) as usize;
                (base + 12 + count * 4) - pc
            }
            0xab => {
                let pad = (4 - ((pc + 1) % 4)) % 4;
                let base = pc + 1 + pad;
                let npairs = i32::from_be_bytes([code[base + 4], code[base + 5], code[base + 6], code[base + 7]]).max(0) as usize;
                (base + 8 + npairs * 8) - pc
            }
            0xc4 => if code[pc + 1] == 0x84 { 6 } else { 4 },
            _ => instr_len(op),
        };
        instrs.push((pc, len));
        pc += len;
    }

    // Pass 2: 计算 old_pc -> new_pc 映射表（包含末尾哨兵 code.len()）
    let mut map = vec![0usize; code.len() + 1];
    let mut new_pc = 0usize;
    for &(opc, olen) in &instrs {
        map[opc] = new_pc;
        let op = code[opc];
        let nlen = if op == 0x12 && widened_ldcs.contains_key(&opc) {
            3
        } else if op == 0x13 && widened_ldcs.contains_key(&opc) {
            2
        } else if op == 0xaa {
            let old_pad = (4 - ((opc + 1) % 4)) % 4;
            let new_pad = (4 - ((new_pc + 1) % 4)) % 4;
            olen - old_pad + new_pad
        } else if op == 0xab {
            let old_pad = (4 - ((opc + 1) % 4)) % 4;
            let new_pad = (4 - ((new_pc + 1) % 4)) % 4;
            olen - old_pad + new_pad
        } else {
            olen
        };
        new_pc += nlen;
    }
    map[code.len()] = new_pc;

    // Pass 3: 按新偏移重写字节码
    let mut out = Vec::with_capacity(new_pc);
    for &(opc, olen) in &instrs {
        let npc = map[opc];
        let op = code[opc];
        if op == 0x12 {
            if let Some(&new_idx) = widened_ldcs.get(&opc) {
                out.push(0x13); // ldc_w
                out.extend_from_slice(&new_idx.to_be_bytes());
                continue;
            }
        } else if op == 0x13 {
            if let Some(&new_idx) = widened_ldcs.get(&opc) {
                out.push(0x12); // ldc (narrowed from ldc_w in fresh_cp mode)
                out.push(new_idx as u8);
                continue;
            }
        }
        match op {
            // 16-bit signed branch targets: if*, goto, jsr, ifnull, ifnonnull
            0x99..=0xa8 | 0xc6 | 0xc7 => {
                let rel = i16::from_be_bytes([code[opc + 1], code[opc + 2]]) as isize;
                let target_old = (opc as isize + rel) as usize;
                let target_new = map[target_old] as isize;
                let new_rel = (target_new - npc as isize) as i16;
                out.push(op);
                out.extend_from_slice(&new_rel.to_be_bytes());
            }
            // 32-bit signed branch targets: goto_w, jsr_w
            0xc8 | 0xc9 => {
                let rel = i32::from_be_bytes([code[opc + 1], code[opc + 2], code[opc + 3], code[opc + 4]]) as isize;
                let target_old = (opc as isize + rel) as usize;
                let target_new = map[target_old] as isize;
                let new_rel = (target_new - npc as isize) as i32;
                out.push(op);
                out.extend_from_slice(&new_rel.to_be_bytes());
            }
            // tableswitch
            0xaa => {
                out.push(0xaa);
                let new_pad = (4 - ((npc + 1) % 4)) % 4;
                for _ in 0..new_pad {
                    out.push(0);
                }
                let old_pad = (4 - ((opc + 1) % 4)) % 4;
                let base = opc + 1 + old_pad;
                let def = i32::from_be_bytes([code[base], code[base + 1], code[base + 2], code[base + 3]]) as isize;
                let new_def = (map[(opc as isize + def) as usize] as isize - npc as isize) as i32;
                out.extend_from_slice(&new_def.to_be_bytes());
                // low, high verbatim
                out.extend_from_slice(&code[base + 4..base + 12]);
                let low = i32::from_be_bytes([code[base + 4], code[base + 5], code[base + 6], code[base + 7]]);
                let high = i32::from_be_bytes([code[base + 8], code[base + 9], code[base + 10], code[base + 11]]);
                let count = (high - low + 1).max(0) as usize;
                for k in 0..count {
                    let off_p = base + 12 + k * 4;
                    let rel = i32::from_be_bytes([code[off_p], code[off_p + 1], code[off_p + 2], code[off_p + 3]]) as isize;
                    let nrel = (map[(opc as isize + rel) as usize] as isize - npc as isize) as i32;
                    out.extend_from_slice(&nrel.to_be_bytes());
                }
            }
            // lookupswitch
            0xab => {
                out.push(0xab);
                let new_pad = (4 - ((npc + 1) % 4)) % 4;
                for _ in 0..new_pad {
                    out.push(0);
                }
                let old_pad = (4 - ((opc + 1) % 4)) % 4;
                let base = opc + 1 + old_pad;
                let def = i32::from_be_bytes([code[base], code[base + 1], code[base + 2], code[base + 3]]) as isize;
                let new_def = (map[(opc as isize + def) as usize] as isize - npc as isize) as i32;
                out.extend_from_slice(&new_def.to_be_bytes());
                out.extend_from_slice(&code[base + 4..base + 8]);
                let npairs = i32::from_be_bytes([code[base + 4], code[base + 5], code[base + 6], code[base + 7]]).max(0) as usize;
                for k in 0..npairs {
                    let pair_p = base + 8 + k * 8;
                    out.extend_from_slice(&code[pair_p..pair_p + 4]); // match key
                    let rel = i32::from_be_bytes([code[pair_p + 4], code[pair_p + 5], code[pair_p + 6], code[pair_p + 7]]) as isize;
                    let nrel = (map[(opc as isize + rel) as usize] as isize - npc as isize) as i32;
                    out.extend_from_slice(&nrel.to_be_bytes());
                }
            }
            _ => {
                out.extend_from_slice(&code[opc..opc + olen]);
            }
        }
    }
    (out, map)
}

fn relocate_vtype_uninit(vt: &mut VerificationType, map: &[usize]) {
    if let VerificationType::Uninitialized(off) = vt {
        *off = map[(*off as usize).min(map.len() - 1)] as u16;
    }
}

fn relocate_smt_frames(frames: &mut [SmtFrame], map: &[usize]) {
    let mut old_pc: i32 = -1;
    let mut prev_new_pc: i32 = -1;
    for (idx, f) in frames.iter_mut().enumerate() {
        let old_delta = f.offset_delta() as i32;
        old_pc = if idx == 0 { old_delta } else { old_pc + old_delta + 1 };
        let new_pc = map[(old_pc.max(0) as usize).min(map.len() - 1)] as i32;
        let new_delta = if idx == 0 { new_pc } else { new_pc - prev_new_pc - 1 } as u16;
        prev_new_pc = new_pc;

        match f {
            SmtFrame::Same(t) => {
                if new_delta <= 63 {
                    *t = new_delta as u8;
                } else {
                    *f = SmtFrame::SameExt(new_delta);
                }
            }
            SmtFrame::SameLocals1StackItem(t, vt) => {
                relocate_vtype_uninit(vt, map);
                if new_delta <= 63 {
                    *t = (64 + new_delta) as u8;
                } else {
                    *f = SmtFrame::SameLocals1StackItemExt(new_delta, vt.clone());
                }
            }
            SmtFrame::SameLocals1StackItemExt(d, vt) => {
                *d = new_delta;
                relocate_vtype_uninit(vt, map);
            }
            SmtFrame::Chop(_, d) | SmtFrame::SameExt(d) => {
                *d = new_delta;
            }
            SmtFrame::Append(_, d, locals) => {
                *d = new_delta;
                for vt in locals {
                    relocate_vtype_uninit(vt, map);
                }
            }
            SmtFrame::Full(d, locals, stack) => {
                *d = new_delta;
                for vt in locals {
                    relocate_vtype_uninit(vt, map);
                }
                for vt in stack {
                    relocate_vtype_uninit(vt, map);
                }
            }
        }
    }
}

/// 固定长度 JVM 指令字节数查表（tableswitch / lookupswitch / wide 已单独处理）。
fn instr_len(op: u8) -> usize {
    match op {
        0x10 | 0x12 | 0x15..=0x19 | 0x36..=0x3a | 0xa9 | 0xbc => 2,
        0x11
        | 0x13
        | 0x14
        | 0x84
        | 0x99..=0xa8
        | 0xb2..=0xb8
        | 0xbb
        | 0xbd
        | 0xc0
        | 0xc1
        | 0xc6
        | 0xc7 => 3,
        0xc5 => 4,
        0xb9 | 0xba | 0xc8 | 0xc9 => 5,
        _ => 1,
    }
}

// =========================================================================
// 二进制读写与 Modified UTF-8
// =========================================================================

fn write_cp(out: &mut Vec<u8>, entries: &[CpEntry]) {
    wu16(out, entries.len() as u16);
    let mut i = 1usize;
    while i < entries.len() {
        match &entries[i] {
            CpEntry::Empty => {}
            CpEntry::Utf8(s) => {
                out.push(1);
                let enc = encode_mutf8(s);
                wu16(out, enc.len() as u16);
                out.extend_from_slice(&enc);
            }
            CpEntry::Int(v) => {
                out.push(3);
                wu32(out, *v);
            }
            CpEntry::Float(v) => {
                out.push(4);
                wu32(out, *v);
            }
            CpEntry::Long(v) => {
                out.push(5);
                wu64(out, *v);
                i += 1;
            }
            CpEntry::Double(v) => {
                out.push(6);
                wu64(out, *v);
                i += 1;
            }
            CpEntry::Class(a) => {
                out.push(7);
                wu16(out, *a);
            }
            CpEntry::String(a) => {
                out.push(8);
                wu16(out, *a);
            }
            CpEntry::Fieldref(a, b) => {
                out.push(9);
                wu16(out, *a);
                wu16(out, *b);
            }
            CpEntry::Methodref(a, b) => {
                out.push(10);
                wu16(out, *a);
                wu16(out, *b);
            }
            CpEntry::InterfaceMethodref(a, b) => {
                out.push(11);
                wu16(out, *a);
                wu16(out, *b);
            }
            CpEntry::NameAndType(a, b) => {
                out.push(12);
                wu16(out, *a);
                wu16(out, *b);
            }
            CpEntry::MethodHandle(k, r) => {
                out.push(15);
                out.push(*k);
                wu16(out, *r);
            }
            CpEntry::MethodType(a) => {
                out.push(16);
                wu16(out, *a);
            }
            CpEntry::Dynamic(a, b) => {
                out.push(17);
                wu16(out, *a);
                wu16(out, *b);
            }
            CpEntry::InvokeDynamic(a, b) => {
                out.push(18);
                wu16(out, *a);
                wu16(out, *b);
            }
            CpEntry::Module(a) => {
                out.push(19);
                wu16(out, *a);
            }
            CpEntry::Package(a) => {
                out.push(20);
                wu16(out, *a);
            }
        }
        i += 1;
    }
}

fn write_out_members(out: &mut Vec<u8>, members: &[OutMember]) {
    wu16(out, members.len() as u16);
    for m in members {
        wu16(out, m.access_flags);
        wu16(out, m.name_index);
        wu16(out, m.descriptor_index);
        write_out_attrs(out, &m.attrs);
    }
}

fn write_out_attrs(out: &mut Vec<u8>, attrs: &[OutAttr]) {
    wu16(out, attrs.len() as u16);
    for a in attrs {
        wu16(out, a.name_index);
        wu32(out, a.data.len() as u32);
        out.extend_from_slice(&a.data);
    }
}

fn ru8(b: &[u8], pos: &mut usize) -> Result<u8> {
    if *pos >= b.len() {
        return Err(Error::Other("class 文件意外截断 (u8)".into()));
    }
    let v = b[*pos];
    *pos += 1;
    Ok(v)
}

fn ru16(b: &[u8], pos: &mut usize) -> Result<u16> {
    if *pos + 2 > b.len() {
        return Err(Error::Other("class 文件意外截断 (u16)".into()));
    }
    let v = u16::from_be_bytes([b[*pos], b[*pos + 1]]);
    *pos += 2;
    Ok(v)
}

fn ru32(b: &[u8], pos: &mut usize) -> Result<u32> {
    if *pos + 4 > b.len() {
        return Err(Error::Other("class 文件意外截断 (u32)".into()));
    }
    let v = u32::from_be_bytes([b[*pos], b[*pos + 1], b[*pos + 2], b[*pos + 3]]);
    *pos += 4;
    Ok(v)
}

fn ru64(b: &[u8], pos: &mut usize) -> Result<u64> {
    if *pos + 8 > b.len() {
        return Err(Error::Other("class 文件意外截断 (u64)".into()));
    }
    let v = u64::from_be_bytes([
        b[*pos],
        b[*pos + 1],
        b[*pos + 2],
        b[*pos + 3],
        b[*pos + 4],
        b[*pos + 5],
        b[*pos + 6],
        b[*pos + 7],
    ]);
    *pos += 8;
    Ok(v)
}

fn wu16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_be_bytes());
}
fn wu32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_be_bytes());
}
fn wu64(out: &mut Vec<u8>, v: u64) {
    out.extend_from_slice(&v.to_be_bytes());
}

fn decode_mutf8(bytes: &[u8]) -> String {
    if !bytes.contains(&0xC0) {
        if let Ok(s) = std::str::from_utf8(bytes) {
            return s.to_string();
        }
    }
    let mut utf16 = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let a = bytes[i];
        if a & 0x80 == 0 {
            utf16.push(a as u16);
            i += 1;
        } else if (a & 0xE0) == 0xC0 && i + 1 < bytes.len() {
            let b = bytes[i + 1];
            utf16.push((((a & 0x1F) as u16) << 6) | ((b & 0x3F) as u16));
            i += 2;
        } else if (a & 0xF0) == 0xE0 && i + 2 < bytes.len() {
            let b = bytes[i + 1];
            let c = bytes[i + 2];
            utf16.push(
                (((a & 0x0F) as u16) << 12)
                    | (((b & 0x3F) as u16) << 6)
                    | ((c & 0x3F) as u16),
            );
            i += 3;
        } else {
            utf16.push(a as u16);
            i += 1;
        }
    }
    String::from_utf16_lossy(&utf16)
}

fn encode_mutf8(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    for u in s.encode_utf16() {
        if u >= 0x0001 && u <= 0x007F {
            out.push(u as u8);
        } else if u == 0 || (0x0080..=0x07FF).contains(&u) {
            out.push(0xC0 | ((u >> 6) as u8 & 0x1F));
            out.push(0x80 | (u as u8 & 0x3F));
        } else {
            out.push(0xE0 | ((u >> 12) as u8 & 0x0F));
            out.push(0x80 | ((u >> 6) as u8 & 0x3F));
            out.push(0x80 | (u as u8 & 0x3F));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signature_remap_preserves_generics_and_inner() {
        let mut m = MappingSet::default();
        m.classes.insert("a".into(), "com/example/Foo".into());
        m.classes.insert("b".into(), "com/example/Bar".into());
        m.classes
            .insert("a$c".into(), "com/example/Foo$Inner".into());
        assert_eq!(
            remap_signature("Ljava/util/List<La;>;", &m),
            "Ljava/util/List<Lcom/example/Foo;>;"
        );
        assert_eq!(
            remap_signature("(La$c<Lb;>;)V", &m),
            "(Lcom/example/Foo$Inner<Lcom/example/Bar;>;)V"
        );
        assert_eq!(
            remap_signature("La<Lb;>.c;", &m),
            "Lcom/example/Foo<Lcom/example/Bar;>.Inner;"
        );
    }

    #[test]
    fn record_object_methods_bsm_respects_fresh_cp_mode() {
        let mut m = MappingSet::default();
        m.classes.insert("eie$a".into(), "com/mojang/blaze3d/vertex/BufferBuilder$DrawState".into());
        m.fields
            .entry("eie$a".into())
            .or_default()
            .insert("a".into(), "f_85733_".into());

        // 构造包含 ObjectMethods.bootstrap 与 GETFIELD MethodHandle 的最小常量池
        let orig_cp = vec![
            CpEntry::Empty,                                  // #0
            CpEntry::Utf8("eie$a".into()),                         // #1
            CpEntry::Class(1),                                     // #2
            CpEntry::Utf8("format".into()),                        // #3
            CpEntry::String(3),                                    // #4 (bsm_args[1])
            CpEntry::Utf8("a".into()),                             // #5
            CpEntry::Utf8("I".into()),                             // #6
            CpEntry::NameAndType(5, 6),                            // #7
            CpEntry::Fieldref(2, 7),                               // #8
            CpEntry::MethodHandle(1, 8),                           // #9 (REF_getField)
            CpEntry::Utf8("java/lang/runtime/ObjectMethods".into()), // #10
            CpEntry::Class(10),                                    // #11
            CpEntry::Utf8("bootstrap".into()),                     // #12
            CpEntry::Utf8("(Ljava/lang/invoke/MethodHandles$Lookup;Ljava/lang/String;Ljava/lang/invoke/TypeDescriptor;Ljava/lang/Class;Ljava/lang/String;[Ljava/lang/invoke/MethodHandle;)Ljava/lang/Object;".into()), // #13
            CpEntry::NameAndType(12, 13),                          // #14
            CpEntry::Methodref(11, 14),                            // #15
            CpEntry::MethodHandle(6, 15),                          // #16 (REF_invokeStatic)
            CpEntry::Utf8("toString".into()),                      // #17
            CpEntry::Utf8("(Leie$a;)Ljava/lang/String;".into()),   // #18
            CpEntry::NameAndType(17, 18),                          // #19
            CpEntry::InvokeDynamic(0, 19),                         // #20
        ];
        let orig_bsms = vec![(16u16, vec![2u16, 4u16, 9u16])];
        let hierarchy = ClassHierarchy::default();

        // FART 0.1.x (fresh_cp = false): 保留原始 bsm_args[1] ("format")，不追加新的字段名字符串
        let mut sym_v0 = SymbolTable::from_parsed(orig_cp.clone(), orig_bsms.clone(), false, false);
        remap_indy_cp_index(20, &mut sym_v0, &m, &hierarchy);
        assert_eq!(sym_v0.bsms.len(), 2);
        assert_eq!(sym_v0.bsms[1].1[1], 4); // 复用原始 #4 String("format")

        // FART 1.x / NeoForge (fresh_cp = true, asm6_mode = false): 重映射 bsm_args[1] 为 "f_85733_"
        let mut sym_v1 = SymbolTable::from_parsed(orig_cp, orig_bsms, true, false);
        remap_indy_cp_index(20, &mut sym_v1, &m, &hierarchy);
        assert_eq!(sym_v1.bsms.len(), 1);
        let mapped_str_idx = sym_v1.bsms[0].1[1];
        match sym_v1.entries.get(mapped_str_idx as usize) {
            Some(CpEntry::String(ui)) => match sym_v1.entries.get(*ui as usize) {
                Some(CpEntry::Utf8(val)) => assert_eq!(val, "f_85733_"),
                other => panic!("unexpected utf8 entry: {other:?}"),
            },
            other => panic!("unexpected string entry: {other:?}"),
        }
    }
}
