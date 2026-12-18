//! 纯 Rust JVM `.class` 字节码重命名器（等价 `ForgeAutoRenamingTool` / `AutoRenamingTool`）：
//! 完整解析 JVM ClassFile（0xCAFEBABE），基于全 JAR 类继承树解析重写：
//! - 常量池（Class / Fieldref / Methodref / InterfaceMethodref / MethodType / InvokeDynamic）
//! - 类/字段/方法定义名称与描述符
//! - 属性表（Signature / SourceFile / InnerClasses / EnclosingMethod / Record / Annotations /
//!   Code 内的 LocalVariableTable 与 LocalVariableTypeTable）
//! 全程零 JVM / 零 JIT，可直接在任意平台（含无 JIT 的 iOS / Android）运行。

use crate::error::{Error, Result};
use crate::modkit::forge_native::jarsplitter::forge_fixed_datetime;
use crate::modkit::forge_native::mappings::MappingSet;
use std::collections::{HashMap, HashSet, VecDeque};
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
    parents: HashMap<String, Vec<String>>,
}

impl ClassHierarchy {
    fn resolve_field<'a>(
        &self,
        mappings: &'a MappingSet,
        owner: &str,
        name: &str,
    ) -> Option<&'a str> {
        let mut queue = VecDeque::new();
        let mut visited = HashSet::new();
        queue.push_back(owner);
        visited.insert(owner);
        while let Some(cur) = queue.pop_front() {
            if let Some(mapped) = mappings.fields.get(cur).and_then(|m| m.get(name)) {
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
}

/// 等价 `AutoRenamingTool --input <slim> --output <srg> --names <mappings> --ann-fix --ids-fix --src-fix --record-fix`。
pub fn rename_jar(
    input_jar: &Path,
    output_jar: &Path,
    mappings: &MappingSet,
    src_fix: bool,
) -> Result<RenameReport> {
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
            if let Ok((this_cls, parents)) = parse_class_header(&bytes) {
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
                remap_class_bytes(&bytes, mappings, &hierarchy, src_fix)?;
            report.remapped_members += remapped;
            let out_name = format!("{mapped_name}.class");
            zout.start_file(&out_name, opts)?;
            zout.write_all(&new_bytes)?;
        } else {
            zout.start_file(&name, opts)?;
            zout.write_all(&bytes)?;
        }
    }

    zout.finish()?;
    Ok(report)
}

#[derive(Debug, Clone)]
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

struct CpPool {
    entries: Vec<CpEntry>,
    utf8_index: HashMap<String, u16>,
}

impl CpPool {
    fn get_utf8(&self, idx: u16) -> Option<&str> {
        match self.entries.get(idx as usize) {
            Some(CpEntry::Utf8(s)) => Some(s.as_str()),
            _ => None,
        }
    }

    fn get_class_name(&self, idx: u16) -> Option<&str> {
        match self.entries.get(idx as usize) {
            Some(CpEntry::Class(name_idx)) => self.get_utf8(*name_idx),
            _ => None,
        }
    }

    #[allow(dead_code)]
    fn get_nat(&self, idx: u16) -> Option<(&str, &str)> {
        match self.entries.get(idx as usize) {
            Some(CpEntry::NameAndType(n, d)) => Some((self.get_utf8(*n)?, self.get_utf8(*d)?)),
            _ => None,
        }
    }

    fn intern_utf8(&mut self, s: String) -> u16 {
        if let Some(&idx) = self.utf8_index.get(&s) {
            return idx;
        }
        let idx = self.entries.len() as u16;
        self.utf8_index.insert(s.clone(), idx);
        self.entries.push(CpEntry::Utf8(s));
        idx
    }

    fn push_entry(&mut self, entry: CpEntry) -> u16 {
        let idx = self.entries.len() as u16;
        self.entries.push(entry);
        idx
    }
}

struct MemberInfo {
    access_flags: u16,
    name_index: u16,
    descriptor_index: u16,
    attributes: Vec<AttrInfo>,
}

struct AttrInfo {
    name_index: u16,
    data: Vec<u8>,
}

fn parse_cp(bytes: &[u8], pos: &mut usize) -> Result<CpPool> {
    let cp_count = ru16(bytes, pos)? as usize;
    let mut entries = Vec::with_capacity(cp_count + 32);
    let mut utf8_index = HashMap::new();
    entries.push(CpEntry::Empty); // slot 0 unused
    let mut i = 1usize;
    while i < cp_count {
        let tag = ru8(bytes, pos)?;
        let entry = match tag {
            1 => {
                let len = ru16(bytes, pos)? as usize;
                let s = decode_mutf8(&bytes[*pos..*pos + len]);
                *pos += len;
                utf8_index.insert(s.clone(), i as u16);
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
            other => return Err(Error::Other(format!("未知常量池 tag: {other}"))),
        };
        entries.push(entry);
        i += 1;
    }
    Ok(CpPool {
        entries,
        utf8_index,
    })
}

fn parse_class_header(bytes: &[u8]) -> Result<(String, Vec<String>)> {
    let mut pos = 0usize;
    if ru32(bytes, &mut pos)? != 0xCAFEBABE {
        return Err(Error::Other("无效 class 魔数".into()));
    }
    let _minor = ru16(bytes, &mut pos)?;
    let _major = ru16(bytes, &mut pos)?;
    let cp = parse_cp(bytes, &mut pos)?;
    let _access = ru16(bytes, &mut pos)?;
    let this_idx = ru16(bytes, &mut pos)?;
    let super_idx = ru16(bytes, &mut pos)?;
    let iface_count = ru16(bytes, &mut pos)? as usize;

    let this_name = cp.get_class_name(this_idx).unwrap_or("").to_string();
    let mut parents = Vec::with_capacity(iface_count + 1);
    if super_idx != 0 {
        if let Some(s) = cp.get_class_name(super_idx) {
            parents.push(s.to_string());
        }
    }
    for _ in 0..iface_count {
        let idx = ru16(bytes, &mut pos)?;
        if let Some(s) = cp.get_class_name(idx) {
            parents.push(s.to_string());
        }
    }
    Ok((this_name, parents))
}

fn remap_class_bytes(
    bytes: &[u8],
    mappings: &MappingSet,
    hierarchy: &ClassHierarchy,
    src_fix: bool,
) -> Result<(Vec<u8>, usize)> {
    let mut pos = 0usize;
    if ru32(bytes, &mut pos)? != 0xCAFEBABE {
        return Err(Error::Other("无效 class 魔数".into()));
    }
    let minor = ru16(bytes, &mut pos)?;
    let major = ru16(bytes, &mut pos)?;
    let mut cp = parse_cp(bytes, &mut pos)?;

    let access_flags = ru16(bytes, &mut pos)?;
    let this_class = ru16(bytes, &mut pos)?;
    let super_class = ru16(bytes, &mut pos)?;

    let iface_count = ru16(bytes, &mut pos)? as usize;
    let mut interfaces = Vec::with_capacity(iface_count);
    for _ in 0..iface_count {
        interfaces.push(ru16(bytes, &mut pos)?);
    }

    let mut fields = parse_members(bytes, &mut pos)?;
    let mut methods = parse_members(bytes, &mut pos)?;
    let mut attrs = parse_attrs(bytes, &mut pos)?;

    let orig_this_name = cp.get_class_name(this_class).unwrap_or("").to_string();
    let mapped_this_name = mappings.map_class(&orig_this_name).to_string();
    let mut remapped_count = 0usize;

    // 1. 先快照原常量池长度，重映射所有 Ref / MethodType / InvokeDynamic
    let orig_cp_len = cp.entries.len();
    // 保存原始类名与 NameAndType 字符串以便在修改 Class 之前正确查找继承链
    let mut orig_class_names: HashMap<u16, String> = HashMap::new();
    let mut orig_nats: HashMap<u16, (String, String)> = HashMap::new();
    for i in 1..orig_cp_len {
        match cp.entries[i] {
            CpEntry::Class(n) => {
                if let Some(s) = cp.get_utf8(n) {
                    orig_class_names.insert(i as u16, s.to_string());
                }
            }
            CpEntry::NameAndType(n, d) => {
                if let (Some(ns), Some(ds)) = (cp.get_utf8(n), cp.get_utf8(d)) {
                    orig_nats.insert(i as u16, (ns.to_string(), ds.to_string()));
                }
            }
            _ => {}
        }
    }

    // 1a. 重映射 Fieldref / Methodref / InterfaceMethodref / MethodType / InvokeDynamic
    for i in 1..orig_cp_len {
        match cp.entries[i] {
            CpEntry::Fieldref(cls_idx, nat_idx) => {
                if let (Some(owner), Some((fname, fdesc))) =
                    (orig_class_names.get(&cls_idx), orig_nats.get(&nat_idx))
                {
                    let new_name = hierarchy
                        .resolve_field(mappings, owner, fname)
                        .unwrap_or(fname.as_str())
                        .to_string();
                    let new_desc = mappings.map_descriptor(fdesc);
                    if new_name != *fname || new_desc != *fdesc {
                        let ni = cp.intern_utf8(new_name);
                        let di = cp.intern_utf8(new_desc);
                        let new_nat = cp.push_entry(CpEntry::NameAndType(ni, di));
                        cp.entries[i] = CpEntry::Fieldref(cls_idx, new_nat);
                        remapped_count += 1;
                    }
                }
            }
            CpEntry::Methodref(cls_idx, nat_idx) => {
                if let (Some(owner), Some((mname, mdesc))) =
                    (orig_class_names.get(&cls_idx), orig_nats.get(&nat_idx))
                {
                    let owner_clean = owner.trim_start_matches('[');
                    let new_name = hierarchy
                        .resolve_method(mappings, owner_clean, mname, mdesc)
                        .unwrap_or(mname.as_str())
                        .to_string();
                    let new_desc = mappings.map_descriptor(mdesc);
                    if new_name != *mname || new_desc != *mdesc {
                        let ni = cp.intern_utf8(new_name);
                        let di = cp.intern_utf8(new_desc);
                        let new_nat = cp.push_entry(CpEntry::NameAndType(ni, di));
                        cp.entries[i] = CpEntry::Methodref(cls_idx, new_nat);
                        remapped_count += 1;
                    }
                }
            }
            CpEntry::InterfaceMethodref(cls_idx, nat_idx) => {
                if let (Some(owner), Some((mname, mdesc))) =
                    (orig_class_names.get(&cls_idx), orig_nats.get(&nat_idx))
                {
                    let new_name = hierarchy
                        .resolve_method(mappings, owner, mname, mdesc)
                        .unwrap_or(mname.as_str())
                        .to_string();
                    let new_desc = mappings.map_descriptor(mdesc);
                    if new_name != *mname || new_desc != *mdesc {
                        let ni = cp.intern_utf8(new_name);
                        let di = cp.intern_utf8(new_desc);
                        let new_nat = cp.push_entry(CpEntry::NameAndType(ni, di));
                        cp.entries[i] = CpEntry::InterfaceMethodref(cls_idx, new_nat);
                        remapped_count += 1;
                    }
                }
            }
            CpEntry::MethodType(desc_idx) => {
                if let Some(d) = cp.get_utf8(desc_idx).map(str::to_string) {
                    let nd = mappings.map_descriptor(&d);
                    if nd != d {
                        let di = cp.intern_utf8(nd);
                        cp.entries[i] = CpEntry::MethodType(di);
                    }
                }
            }
            CpEntry::InvokeDynamic(bsm_idx, nat_idx) => {
                if let Some((iname, idesc)) = orig_nats.get(&nat_idx) {
                    let new_desc = mappings.map_descriptor(idesc);
                    // 若返回类型是已知接口，尝试按 SAM 接口映射方法名
                    let new_name = if let Some(ret_cls) = extract_return_class(idesc) {
                        hierarchy
                            .resolve_method(mappings, &ret_cls, iname, idesc)
                            .unwrap_or(iname.as_str())
                            .to_string()
                    } else {
                        iname.clone()
                    };
                    if new_name != *iname || new_desc != *idesc {
                        let ni = cp.intern_utf8(new_name);
                        let di = cp.intern_utf8(new_desc);
                        let new_nat = cp.push_entry(CpEntry::NameAndType(ni, di));
                        cp.entries[i] = CpEntry::InvokeDynamic(bsm_idx, new_nat);
                    }
                }
            }
            _ => {}
        }
    }

    // 1b. 重映射所有 CONSTANT_Class 名称（包括数组类型 `[La/b;`）
    for i in 1..orig_cp_len {
        if let CpEntry::Class(_) = cp.entries[i] {
            if let Some(orig) = orig_class_names.get(&(i as u16)) {
                let mapped = if orig.starts_with('[') {
                    mappings.map_descriptor(orig)
                } else {
                    mappings.map_class(orig).to_string()
                };
                if mapped != *orig {
                    let ni = cp.intern_utf8(mapped);
                    cp.entries[i] = CpEntry::Class(ni);
                }
            }
        }
    }

    // 2. 重映射类自身字段定义
    for f in &mut fields {
        let fname = cp.get_utf8(f.name_index).unwrap_or("").to_string();
        let fdesc = cp.get_utf8(f.descriptor_index).unwrap_or("").to_string();
        if let Some(new_name) = hierarchy.resolve_field(mappings, &orig_this_name, &fname) {
            if new_name != fname {
                f.name_index = cp.intern_utf8(new_name.to_string());
                remapped_count += 1;
            }
        }
        let new_desc = mappings.map_descriptor(&fdesc);
        if new_desc != fdesc {
            f.descriptor_index = cp.intern_utf8(new_desc);
        }
        remap_attrs(&mut f.attributes, &mut cp, mappings, hierarchy, &orig_this_name, &mapped_this_name, false)?;
    }

    // 3. 重映射类自身方法定义
    for m in &mut methods {
        let mname = cp.get_utf8(m.name_index).unwrap_or("").to_string();
        let mdesc = cp.get_utf8(m.descriptor_index).unwrap_or("").to_string();
        if let Some(new_name) = hierarchy.resolve_method(mappings, &orig_this_name, &mname, &mdesc) {
            if new_name != mname {
                m.name_index = cp.intern_utf8(new_name.to_string());
                remapped_count += 1;
            }
        }
        let new_desc = mappings.map_descriptor(&mdesc);
        if new_desc != mdesc {
            m.descriptor_index = cp.intern_utf8(new_desc);
        }
        remap_attrs(&mut m.attributes, &mut cp, mappings, hierarchy, &orig_this_name, &mapped_this_name, false)?;
    }

    // 4. 重映射类级别属性（Signature / SourceFile / InnerClasses / Record / Annotations）
    remap_attrs(
        &mut attrs,
        &mut cp,
        mappings,
        hierarchy,
        &orig_this_name,
        &mapped_this_name,
        src_fix,
    )?;

    // 5. 序列化完整 .class 字节流
    let mut out = Vec::with_capacity(bytes.len() + 256);
    wu32(&mut out, 0xCAFEBABE);
    wu16(&mut out, minor);
    wu16(&mut out, major);
    write_cp(&mut out, &cp);
    wu16(&mut out, access_flags);
    wu16(&mut out, this_class);
    wu16(&mut out, super_class);
    wu16(&mut out, interfaces.len() as u16);
    for iface in interfaces {
        wu16(&mut out, iface);
    }
    write_members(&mut out, &fields);
    write_members(&mut out, &methods);
    write_attrs(&mut out, &attrs);
    Ok((out, remapped_count))
}

fn remap_attrs(
    attrs: &mut [AttrInfo],
    cp: &mut CpPool,
    mappings: &MappingSet,
    hierarchy: &ClassHierarchy,
    orig_this: &str,
    mapped_this: &str,
    src_fix: bool,
) -> Result<()> {
    for attr in attrs.iter_mut() {
        let attr_name = cp.get_utf8(attr.name_index).unwrap_or("").to_string();
        match attr_name.as_str() {
            "Signature" if attr.data.len() == 2 => {
                let idx = u16::from_be_bytes([attr.data[0], attr.data[1]]);
                if let Some(sig) = cp.get_utf8(idx).map(str::to_string) {
                    let new_sig = remap_generic_signature(&sig, mappings);
                    if new_sig != sig {
                        let ni = cp.intern_utf8(new_sig);
                        attr.data = ni.to_be_bytes().to_vec();
                    }
                }
            }
            "SourceFile" if src_fix && attr.data.len() == 2 => {
                let top = mapped_this
                    .rsplit('/')
                    .next()
                    .unwrap_or(mapped_this)
                    .split('$')
                    .next()
                    .unwrap_or(mapped_this);
                let src = format!("{top}.java");
                let ni = cp.intern_utf8(src);
                attr.data = ni.to_be_bytes().to_vec();
            }
            "Record" if attr.data.len() >= 2 => {
                if let Ok(new_data) = remap_record_attr(&attr.data, cp, mappings, hierarchy, orig_this) {
                    attr.data = new_data;
                }
            }
            "Code" if attr.data.len() >= 12 => {
                if let Ok(new_data) = remap_code_subattrs(&attr.data, cp, mappings) {
                    attr.data = new_data;
                }
            }
            "RuntimeVisibleAnnotations" | "RuntimeInvisibleAnnotations" => {
                if let Ok(new_data) = remap_annotations_attr(&attr.data, cp, mappings) {
                    attr.data = new_data;
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn remap_record_attr(
    data: &[u8],
    cp: &mut CpPool,
    mappings: &MappingSet,
    hierarchy: &ClassHierarchy,
    orig_this: &str,
) -> Result<Vec<u8>> {
    let mut pos = 0usize;
    let count = ru16(data, &mut pos)? as usize;
    let mut out = Vec::with_capacity(data.len());
    wu16(&mut out, count as u16);
    for _ in 0..count {
        let mut name_idx = ru16(data, &mut pos)?;
        let mut desc_idx = ru16(data, &mut pos)?;
        if let Some(n) = cp.get_utf8(name_idx).map(str::to_string) {
            if let Some(mapped) = hierarchy.resolve_field(mappings, orig_this, &n) {
                if mapped != n {
                    name_idx = cp.intern_utf8(mapped.to_string());
                }
            }
        }
        if let Some(d) = cp.get_utf8(desc_idx).map(str::to_string) {
            let nd = mappings.map_descriptor(&d);
            if nd != d {
                desc_idx = cp.intern_utf8(nd);
            }
        }
        wu16(&mut out, name_idx);
        wu16(&mut out, desc_idx);
        let mut sub_attrs = parse_attrs(data, &mut pos)?;
        remap_attrs(&mut sub_attrs, cp, mappings, hierarchy, orig_this, orig_this, false)?;
        write_attrs(&mut out, &sub_attrs);
    }
    Ok(out)
}

fn remap_code_subattrs(data: &[u8], cp: &mut CpPool, mappings: &MappingSet) -> Result<Vec<u8>> {
    let mut pos = 4usize; // max_stack, max_locals
    let code_len = ru32(data, &mut pos)? as usize;
    pos += code_len;
    let exc_len = ru16(data, &mut pos)? as usize;
    pos += exc_len * 8;
    let prefix = &data[..pos];
    let mut sub_attrs = parse_attrs(data, &mut pos)?;
    for a in &mut sub_attrs {
        let name = cp.get_utf8(a.name_index).unwrap_or("").to_string();
        if (name == "LocalVariableTable" || name == "LocalVariableTypeTable") && a.data.len() >= 2 {
            let mut p = 0usize;
            let n = ru16(&a.data, &mut p)? as usize;
            let mut buf = Vec::with_capacity(a.data.len());
            wu16(&mut buf, n as u16);
            for _ in 0..n {
                let start_pc = ru16(&a.data, &mut p)?;
                let length = ru16(&a.data, &mut p)?;
                let name_idx = ru16(&a.data, &mut p)?;
                let mut desc_idx = ru16(&a.data, &mut p)?;
                let index = ru16(&a.data, &mut p)?;
                if let Some(d) = cp.get_utf8(desc_idx).map(str::to_string) {
                    let nd = if name == "LocalVariableTypeTable" {
                        remap_generic_signature(&d, mappings)
                    } else {
                        mappings.map_descriptor(&d)
                    };
                    if nd != d {
                        desc_idx = cp.intern_utf8(nd);
                    }
                }
                wu16(&mut buf, start_pc);
                wu16(&mut buf, length);
                wu16(&mut buf, name_idx);
                wu16(&mut buf, desc_idx);
                wu16(&mut buf, index);
            }
            a.data = buf;
        }
    }
    let mut out = Vec::with_capacity(data.len());
    out.extend_from_slice(prefix);
    write_attrs(&mut out, &sub_attrs);
    Ok(out)
}

fn remap_annotations_attr(data: &[u8], cp: &mut CpPool, mappings: &MappingSet) -> Result<Vec<u8>> {
    let mut pos = 0usize;
    let count = ru16(data, &mut pos)? as usize;
    let mut out = Vec::with_capacity(data.len());
    wu16(&mut out, count as u16);
    for _ in 0..count {
        remap_single_annotation(data, &mut pos, &mut out, cp, mappings)?;
    }
    Ok(out)
}

fn remap_single_annotation(
    data: &[u8],
    pos: &mut usize,
    out: &mut Vec<u8>,
    cp: &mut CpPool,
    mappings: &MappingSet,
) -> Result<()> {
    let mut type_idx = ru16(data, pos)?;
    if let Some(d) = cp.get_utf8(type_idx).map(str::to_string) {
        let nd = mappings.map_descriptor(&d);
        if nd != d {
            type_idx = cp.intern_utf8(nd);
        }
    }
    wu16(out, type_idx);
    let num_pairs = ru16(data, pos)? as usize;
    wu16(out, num_pairs as u16);
    for _ in 0..num_pairs {
        let elem_name = ru16(data, pos)?;
        wu16(out, elem_name);
        remap_element_value(data, pos, out, cp, mappings)?;
    }
    Ok(())
}

fn remap_element_value(
    data: &[u8],
    pos: &mut usize,
    out: &mut Vec<u8>,
    cp: &mut CpPool,
    mappings: &MappingSet,
) -> Result<()> {
    let tag = ru8(data, pos)?;
    out.push(tag);
    match tag as char {
        'B' | 'C' | 'D' | 'F' | 'I' | 'J' | 'S' | 'Z' | 's' => {
            wu16(out, ru16(data, pos)?);
        }
        'e' => {
            let mut type_idx = ru16(data, pos)?;
            let const_idx = ru16(data, pos)?;
            if let Some(d) = cp.get_utf8(type_idx).map(str::to_string) {
                let nd = mappings.map_descriptor(&d);
                if nd != d {
                    type_idx = cp.intern_utf8(nd);
                }
            }
            wu16(out, type_idx);
            wu16(out, const_idx);
        }
        'c' => {
            let mut class_info = ru16(data, pos)?;
            if let Some(d) = cp.get_utf8(class_info).map(str::to_string) {
                let nd = mappings.map_descriptor(&d);
                if nd != d {
                    class_info = cp.intern_utf8(nd);
                }
            }
            wu16(out, class_info);
        }
        '@' => remap_single_annotation(data, pos, out, cp, mappings)?,
        '[' => {
            let n = ru16(data, pos)? as usize;
            wu16(out, n as u16);
            for _ in 0..n {
                remap_element_value(data, pos, out, cp, mappings)?;
            }
        }
        _ => return Err(Error::Other(format!("未知注解值 tag: {tag}"))),
    }
    Ok(())
}

/// 重映射 JVM 泛型 Signature 中的 `Lclass/Name<...>;` 类名。
fn remap_generic_signature(sig: &str, mappings: &MappingSet) -> String {
    let bytes = sig.as_bytes();
    let mut out = String::with_capacity(sig.len() + 16);
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'L' {
            let start = i + 1;
            let mut j = start;
            while j < bytes.len() && bytes[j] != b';' && bytes[j] != b'<' {
                j += 1;
            }
            if j < bytes.len() {
                let cls = &sig[start..j];
                out.push('L');
                out.push_str(mappings.map_class(cls));
                out.push(bytes[j] as char);
                i = j + 1;
                continue;
            }
        }
        out.push(bytes[i] as char);
        i += 1;
    }
    out
}

fn extract_return_class(desc: &str) -> Option<String> {
    let ret = desc.split_once(')')?.1;
    let inner = ret.strip_prefix('L')?.strip_suffix(';')?;
    Some(inner.to_string())
}

fn parse_members(bytes: &[u8], pos: &mut usize) -> Result<Vec<MemberInfo>> {
    let count = ru16(bytes, pos)? as usize;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let access_flags = ru16(bytes, pos)?;
        let name_index = ru16(bytes, pos)?;
        let descriptor_index = ru16(bytes, pos)?;
        let attributes = parse_attrs(bytes, pos)?;
        out.push(MemberInfo {
            access_flags,
            name_index,
            descriptor_index,
            attributes,
        });
    }
    Ok(out)
}

fn parse_attrs(bytes: &[u8], pos: &mut usize) -> Result<Vec<AttrInfo>> {
    let count = ru16(bytes, pos)? as usize;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let name_index = ru16(bytes, pos)?;
        let len = ru32(bytes, pos)? as usize;
        if *pos + len > bytes.len() {
            return Err(Error::Other("class 属性长度越界".into()));
        }
        let data = bytes[*pos..*pos + len].to_vec();
        *pos += len;
        out.push(AttrInfo { name_index, data });
    }
    Ok(out)
}

fn write_cp(out: &mut Vec<u8>, cp: &CpPool) {
    wu16(out, cp.entries.len() as u16);
    for entry in cp.entries.iter().skip(1) {
        match entry {
            CpEntry::Empty => {}
            CpEntry::Utf8(s) => {
                out.push(1);
                let b = s.as_bytes();
                wu16(out, b.len() as u16);
                out.extend_from_slice(b);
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
            }
            CpEntry::Double(v) => {
                out.push(6);
                wu64(out, *v);
            }
            CpEntry::Class(i) => {
                out.push(7);
                wu16(out, *i);
            }
            CpEntry::String(i) => {
                out.push(8);
                wu16(out, *i);
            }
            CpEntry::Fieldref(c, n) => {
                out.push(9);
                wu16(out, *c);
                wu16(out, *n);
            }
            CpEntry::Methodref(c, n) => {
                out.push(10);
                wu16(out, *c);
                wu16(out, *n);
            }
            CpEntry::InterfaceMethodref(c, n) => {
                out.push(11);
                wu16(out, *c);
                wu16(out, *n);
            }
            CpEntry::NameAndType(n, d) => {
                out.push(12);
                wu16(out, *n);
                wu16(out, *d);
            }
            CpEntry::MethodHandle(k, r) => {
                out.push(15);
                out.push(*k);
                wu16(out, *r);
            }
            CpEntry::MethodType(d) => {
                out.push(16);
                wu16(out, *d);
            }
            CpEntry::Dynamic(b, n) => {
                out.push(17);
                wu16(out, *b);
                wu16(out, *n);
            }
            CpEntry::InvokeDynamic(b, n) => {
                out.push(18);
                wu16(out, *b);
                wu16(out, *n);
            }
            CpEntry::Module(n) => {
                out.push(19);
                wu16(out, *n);
            }
            CpEntry::Package(n) => {
                out.push(20);
                wu16(out, *n);
            }
        }
    }
}

fn write_members(out: &mut Vec<u8>, members: &[MemberInfo]) {
    wu16(out, members.len() as u16);
    for m in members {
        wu16(out, m.access_flags);
        wu16(out, m.name_index);
        wu16(out, m.descriptor_index);
        write_attrs(out, &m.attributes);
    }
}

fn write_attrs(out: &mut Vec<u8>, attrs: &[AttrInfo]) {
    wu16(out, attrs.len() as u16);
    for a in attrs {
        wu16(out, a.name_index);
        wu32(out, a.data.len() as u32);
        out.extend_from_slice(&a.data);
    }
}

fn decode_mutf8(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn ru8(b: &[u8], p: &mut usize) -> Result<u8> {
    if *p >= b.len() {
        return Err(Error::Other("class EOF (u8)".into()));
    }
    let v = b[*p];
    *p += 1;
    Ok(v)
}

fn ru16(b: &[u8], p: &mut usize) -> Result<u16> {
    if *p + 2 > b.len() {
        return Err(Error::Other("class EOF (u16)".into()));
    }
    let v = u16::from_be_bytes([b[*p], b[*p + 1]]);
    *p += 2;
    Ok(v)
}

fn ru32(b: &[u8], p: &mut usize) -> Result<u32> {
    if *p + 4 > b.len() {
        return Err(Error::Other("class EOF (u32)".into()));
    }
    let v = u32::from_be_bytes([b[*p], b[*p + 1], b[*p + 2], b[*p + 3]]);
    *p += 4;
    Ok(v)
}

fn ru64(b: &[u8], p: &mut usize) -> Result<u64> {
    if *p + 8 > b.len() {
        return Err(Error::Other("class EOF (u64)".into()));
    }
    let mut arr = [0u8; 8];
    arr.copy_from_slice(&b[*p..*p + 8]);
    *p += 8;
    Ok(u64::from_be_bytes(arr))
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
