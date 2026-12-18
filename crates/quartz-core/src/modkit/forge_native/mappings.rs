//! Forge / NeoForge 映射处理（纯 Rust 实现，等价 `installertools` 的
//! `MCP_DATA` / `DOWNLOAD_MOJMAPS` / `MERGE_MAPPING`）。

use crate::error::{Error, Result};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Read;
use std::path::Path;

/// 内存映射表：obf（原始）→ mapped（SRG / Mojmap）。
#[derive(Debug, Clone, Default)]
pub struct MappingSet {
    /// `obf_class -> mapped_class`（内部斜杠形式，如 `a -> com/mojang/math/Axis`）
    pub classes: BTreeMap<String, String>,
    /// `obf_class -> { obf_field -> mapped_field }`
    pub fields: BTreeMap<String, BTreeMap<String, String>>,
    /// `obf_class -> { (obf_method, obf_desc) -> mapped_method }`
    pub methods: BTreeMap<String, BTreeMap<(String, String), String>>,
    /// 供 TSRG2 输出保留的参数映射：`obf_class -> (obf_method, obf_desc) -> Vec<(idx, obf, mapped)>`
    pub params: BTreeMap<String, BTreeMap<(String, String), Vec<(u32, String, String)>>>,
    /// static 方法标记（TSRG2）
    pub static_methods: HashSet<(String, String, String)>,
}

impl MappingSet {
    pub fn class_set(&self) -> HashSet<String> {
        self.classes.keys().cloned().collect()
    }

    pub fn map_class<'a>(&'a self, internal: &'a str) -> &'a str {
        self.classes.get(internal).map(|s| s.as_str()).unwrap_or(internal)
    }

    /// 映射单个 JVM 类型或方法描述符（如 `(La;[Lb;)Lc;`）。
    pub fn map_descriptor(&self, desc: &str) -> String {
        let mut out = String::with_capacity(desc.len() + 16);
        let bytes = desc.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'L' {
                if let Some(semi) = desc[i + 1..].find(';') {
                    let cls = &desc[i + 1..i + 1 + semi];
                    out.push('L');
                    out.push_str(self.map_class(cls));
                    out.push(';');
                    i = i + 1 + semi + 1;
                    continue;
                }
            }
            out.push(bytes[i] as char);
            i += 1;
        }
        out
    }

    /// 反转映射方向（`left -> right` 变为 `right -> left`，含方法描述符同步转换）。
    pub fn reverse(&self) -> MappingSet {
        let mut rev = MappingSet::default();
        for (l_cls, r_cls) in &self.classes {
            rev.classes.insert(r_cls.clone(), l_cls.clone());
        }
        for (l_cls, fmaps) in &self.fields {
            let r_cls = self.map_class(l_cls).to_string();
            let entry = rev.fields.entry(r_cls).or_default();
            for (l_f, r_f) in fmaps {
                entry.insert(r_f.clone(), l_f.clone());
            }
        }
        for (l_cls, mmaps) in &self.methods {
            let r_cls = self.map_class(l_cls).to_string();
            let entry = rev.methods.entry(r_cls).or_default();
            for ((l_m, l_d), r_m) in mmaps {
                let r_d = self.map_descriptor(l_d);
                entry.insert((r_m.clone(), r_d), l_m.clone());
            }
        }
        for (l_cls, pmaps) in &self.params {
            let r_cls = self.map_class(l_cls).to_string();
            let entry = rev.params.entry(r_cls).or_default();
            for ((l_m, l_d), plist) in pmaps {
                let r_m = self
                    .methods
                    .get(l_cls)
                    .and_then(|mm| mm.get(&(l_m.clone(), l_d.clone())))
                    .cloned()
                    .unwrap_or_else(|| l_m.clone());
                let r_d = self.map_descriptor(l_d);
                let rev_plist = plist
                    .iter()
                    .map(|(idx, po, pm)| (*idx, pm.clone(), po.clone()))
                    .collect();
                entry.insert((r_m, r_d), rev_plist);
            }
        }
        for (l_cls, l_m, l_d) in &self.static_methods {
            let r_cls = self.map_class(l_cls).to_string();
            let r_m = self
                .methods
                .get(l_cls)
                .and_then(|mm| mm.get(&(l_m.clone(), l_d.clone())))
                .cloned()
                .unwrap_or_else(|| l_m.clone());
            let r_d = self.map_descriptor(l_d);
            rev.static_methods.insert((r_cls, r_m, r_d));
        }
        rev
    }

    /// 序列化为标准 TSRG1 格式（无 `tsrg2` 头，供 Forge 1.21+ `DOWNLOAD_MOJMAPS --sanitize` 使用）。
    pub fn to_tsrg1(&self) -> String {
        let mut out = String::with_capacity(1024 * 64);
        for (l_cls, r_cls) in &self.classes {
            out.push_str(l_cls);
            out.push(' ');
            out.push_str(r_cls);
            out.push('\n');
            if let Some(fmap) = self.fields.get(l_cls) {
                for (l_f, r_f) in fmap {
                    out.push('\t');
                    out.push_str(l_f);
                    out.push(' ');
                    out.push_str(r_f);
                    out.push('\n');
                }
            }
            if let Some(mmap) = self.methods.get(l_cls) {
                for ((l_m, l_d), r_m) in mmap {
                    out.push('\t');
                    out.push_str(l_m);
                    out.push(' ');
                    out.push_str(l_d);
                    out.push(' ');
                    out.push_str(r_m);
                    out.push('\n');
                }
            }
        }
        out
    }

    /// 序列化为 `tsrg2 left right` 格式。
    pub fn to_tsrg2(&self) -> String {
        let mut out = String::with_capacity(1024 * 64);
        out.push_str("tsrg2 left right\n");
        for (obf_cls, mapped_cls) in &self.classes {
            out.push_str(obf_cls);
            out.push(' ');
            out.push_str(mapped_cls);
            out.push('\n');
            if let Some(fmap) = self.fields.get(obf_cls) {
                for (obf_f, mapped_f) in fmap {
                    out.push('\t');
                    out.push_str(obf_f);
                    out.push(' ');
                    out.push_str(mapped_f);
                    out.push('\n');
                }
            }
            if let Some(mmap) = self.methods.get(obf_cls) {
                for ((obf_m, obf_d), mapped_m) in mmap {
                    out.push('\t');
                    out.push_str(obf_m);
                    out.push(' ');
                    out.push_str(obf_d);
                    out.push(' ');
                    out.push_str(mapped_m);
                    out.push('\n');
                    if self
                        .static_methods
                        .contains(&(obf_cls.clone(), obf_m.clone(), obf_d.clone()))
                    {
                        out.push_str("\t\tstatic\n");
                    }
                    if let Some(plist) = self
                        .params
                        .get(obf_cls)
                        .and_then(|pm| pm.get(&(obf_m.clone(), obf_d.clone())))
                    {
                        for (idx, po, pm) in plist {
                            out.push_str(&format!("\t\t{idx} {po} {pm}\n"));
                        }
                    }
                }
            }
        }
        out
    }
}

/// 等价 `installertools --task MCP_DATA --input <mcp_config.zip> --output <out> --key <key>`。
pub fn extract_mcp_data(mcp_zip: &Path, key: &str, output: &Path) -> Result<()> {
    let file = std::fs::File::open(mcp_zip)
        .map_err(|e| Error::Other(format!("无法打开 MCP zip ({}): {e}", mcp_zip.display())))?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|e| Error::Other(format!("MCP zip 格式错误: {e}")))?;

    let mut cfg_text = String::new();
    {
        let mut cfg_entry = archive
            .by_name("config.json")
            .map_err(|e| Error::Other(format!("MCP zip 缺少 config.json: {e}")))?;
        cfg_entry.read_to_string(&mut cfg_text)?;
    }
    let cfg: serde_json::Value = serde_json::from_str(&cfg_text)?;
    let data = cfg
        .get("data")
        .ok_or_else(|| Error::Other("MCP config.json 缺少 data 字段".into()))?;
    let entry_path = match data.get(key) {
        Some(serde_json::Value::String(s)) => s.clone(),
        Some(serde_json::Value::Object(map)) => map
            .get("client")
            .and_then(|v| v.as_str())
            .ok_or_else(|| Error::Other(format!("MCP config.json data.{key} 缺少 client 项")))?
            .to_string(),
        _ => {
            return Err(Error::Other(format!(
                "MCP config.json 缺少 data.{key}"
            )))
        }
    };

    let mut entry = archive
        .by_name(&entry_path)
        .map_err(|e| Error::Other(format!("MCP zip 缺少条目 {entry_path}: {e}")))?;
    let mut bytes = Vec::new();
    entry.read_to_end(&mut bytes)?;
    if let Some(parent) = output.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(output, bytes)?;
    Ok(())
}

/// 自动识别 ProGuard `.txt` 或 TSRG/TSRG2 文本并解析（支持 `reverse` 反转）。
pub fn parse_mappings_auto(text: &str, reverse: bool) -> Result<MappingSet> {
    let first_data = text
        .lines()
        .map(|l| l.trim_end_matches('\r'))
        .find(|l| !l.is_empty() && !l.starts_with('#'));
    let is_proguard = first_data
        .map(|l| l.contains(" -> ") && l.ends_with(':'))
        .unwrap_or(false);
    if is_proguard {
        parse_proguard(text, reverse)
    } else {
        let m = parse_tsrg(text)?;
        Ok(if reverse { m.reverse() } else { m })
    }
}

/// 读取并解析 LZMA1 压缩的 TSRG/TSRG2 文件（如 NeoForge `neoform-...-mappings.tsrg.lzma`）。
pub fn parse_tsrg_lzma(path: &Path) -> Result<MappingSet> {
    let raw = std::fs::read(path)
        .map_err(|e| Error::Other(format!("无法读取 tsrg.lzma ({}): {e}", path.display())))?;
    let text_bytes = if raw.starts_with(b"tsrg2 ") {
        raw
    } else {
        crate::modkit::forge_native::binpatch::decompress_lzma1(&raw)?
    };
    let text = String::from_utf8(text_bytes)
        .map_err(|e| Error::Other(format!("tsrg.lzma 解压后非 UTF-8: {e}")))?;
    parse_tsrg(&text)
}

/// 解析 TSRG / TSRG2 文本。
pub fn parse_tsrg(text: &str) -> Result<MappingSet> {
    let mut set = MappingSet::default();
    let mut cur_class: Option<String> = None;
    let mut cur_method: Option<(String, String)> = None;

    for raw_line in text.lines() {
        let line = raw_line.trim_end_matches('\r');
        if line.is_empty() || line.starts_with("tsrg2 ") || line.starts_with('#') {
            continue;
        }
        if let Some(rest) = line.strip_prefix("\t\t") {
            let (Some(cls), Some(meth)) = (&cur_class, &cur_method) else {
                continue;
            };
            let parts: Vec<&str> = rest.split_whitespace().collect();
            if parts.len() == 1 && parts[0] == "static" {
                set.static_methods
                    .insert((cls.clone(), meth.0.clone(), meth.1.clone()));
            } else if parts.len() >= 3 {
                if let Ok(idx) = parts[0].parse::<u32>() {
                    set.params
                        .entry(cls.clone())
                        .or_default()
                        .entry(meth.clone())
                        .or_default()
                        .push((idx, parts[1].to_string(), parts[2].to_string()));
                }
            }
        } else if let Some(rest) = line.strip_prefix('\t') {
            let Some(cls) = &cur_class else { continue };
            let parts: Vec<&str> = rest.split_whitespace().collect();
            if parts.len() >= 3 && parts[1].starts_with('(') {
                let key = (parts[0].to_string(), parts[1].to_string());
                set.methods
                    .entry(cls.clone())
                    .or_default()
                    .insert(key.clone(), parts[2].to_string());
                cur_method = Some(key);
            } else if parts.len() >= 2 {
                set.fields
                    .entry(cls.clone())
                    .or_default()
                    .insert(parts[0].to_string(), parts[1].to_string());
                cur_method = None;
            }
        } else {
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() >= 2 {
                let obf = parts[0].to_string();
                let mapped = parts[1].to_string();
                set.classes.insert(obf.clone(), mapped);
                cur_class = Some(obf);
                cur_method = None;
            }
        }
    }
    Ok(set)
}

/// 解析 Mojang ProGuard `.txt` 映射。
/// ProGuard 原始方向是 `official -> obf`；传 `reverse = true`（即 `--reverse-right`）
/// 会反转为 `obf -> official`（含方法描述符反向转换），直接与 TSRG 的 `obf` 键对齐。
pub fn parse_proguard(text: &str, reverse: bool) -> Result<MappingSet> {
    // 第一遍：收集全量类映射，用于将方法参数/返回类型转换成 obf 描述符
    let mut off_to_obf: HashMap<String, String> = HashMap::new();
    for raw_line in text.lines() {
        let line = raw_line.trim_end_matches('\r');
        if line.is_empty() || line.starts_with('#') || line.starts_with(' ') || line.starts_with('\t') {
            continue;
        }
        if let Some((lhs, rhs)) = line.split_once(" -> ") {
            let off = lhs.trim().replace('.', "/");
            let obf = rhs.trim().trim_end_matches(':').replace('.', "/");
            off_to_obf.insert(off, obf);
        }
    }

    let mut set = MappingSet::default();
    let mut cur_off = String::new();
    let mut cur_obf = String::new();

    for raw_line in text.lines() {
        let line = raw_line.trim_end_matches('\r');
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if !line.starts_with(' ') && !line.starts_with('\t') {
            if let Some((lhs, rhs)) = line.split_once(" -> ") {
                cur_off = lhs.trim().replace('.', "/");
                cur_obf = rhs.trim().trim_end_matches(':').replace('.', "/");
                if reverse {
                    set.classes.insert(cur_obf.clone(), cur_off.clone());
                } else {
                    set.classes.insert(cur_off.clone(), cur_obf.clone());
                }
            }
            continue;
        }
        let trimmed = line.trim();
        let Some((lhs, rhs)) = trimmed.split_once(" -> ") else {
            continue;
        };
        let obf_member = rhs.trim();
        // 去掉可选行号前缀 `12:34:`
        let lhs_no_lines = strip_proguard_lines(lhs.trim());
        let Some((ret_ty, member_sig)) = lhs_no_lines.split_once(' ') else {
            continue;
        };
        if let Some((mname, args_part)) = member_sig.split_once('(') {
            let args_str = args_part.trim_end_matches(')');
            if reverse {
                let obf_desc = proguard_method_desc(args_str, ret_ty, Some(&off_to_obf));
                set.methods
                    .entry(cur_obf.clone())
                    .or_default()
                    .insert((obf_member.to_string(), obf_desc), mname.to_string());
            } else {
                let off_desc = proguard_method_desc(args_str, ret_ty, None);
                set.methods
                    .entry(cur_off.clone())
                    .or_default()
                    .insert((mname.to_string(), off_desc), obf_member.to_string());
            }
        } else {
            let fname = member_sig.trim();
            if reverse {
                set.fields
                    .entry(cur_obf.clone())
                    .or_default()
                    .insert(obf_member.to_string(), fname.to_string());
            } else {
                set.fields
                    .entry(cur_off.clone())
                    .or_default()
                    .insert(fname.to_string(), obf_member.to_string());
            }
        }
    }
    Ok(set)
}

fn strip_proguard_lines(s: &str) -> &str {
    // 形如 `12:34:void foo()` 或 `void foo()`
    let bytes = s.as_bytes();
    let mut colon_count = 0;
    for (i, &b) in bytes.iter().enumerate() {
        if b == b':' {
            colon_count += 1;
            if colon_count == 2 {
                return &s[i + 1..];
            }
        } else if !b.is_ascii_digit() {
            break;
        }
    }
    s
}

fn proguard_type_to_jvm(ty: &str, class_map: Option<&HashMap<String, String>>) -> String {
    let mut t = ty.trim();
    let mut dims = 0usize;
    while let Some(stripped) = t.strip_suffix("[]") {
        dims += 1;
        t = stripped;
    }
    let mut out = "[".repeat(dims);
    match t {
        "void" => out.push('V'),
        "boolean" => out.push('Z'),
        "byte" => out.push('B'),
        "char" => out.push('C'),
        "short" => out.push('S'),
        "int" => out.push('I'),
        "long" => out.push('J'),
        "float" => out.push('F'),
        "double" => out.push('D'),
        other => {
            let internal = other.replace('.', "/");
            let mapped = class_map
                .and_then(|m| m.get(&internal))
                .map(|s| s.as_str())
                .unwrap_or(&internal);
            out.push('L');
            out.push_str(mapped);
            out.push(';');
        }
    }
    out
}

fn proguard_method_desc(
    args: &str,
    ret_ty: &str,
    class_map: Option<&HashMap<String, String>>,
) -> String {
    let mut out = String::from("(");
    if !args.trim().is_empty() {
        for arg in args.split(',') {
            out.push_str(&proguard_type_to_jvm(arg, class_map));
        }
    }
    out.push(')');
    out.push_str(&proguard_type_to_jvm(ret_ty, class_map));
    out
}

/// 等价 `installertools --task MERGE_MAPPING`：
/// 用 `right`（反转后的 Mojmap）覆盖 `left`（MCP TSRG）里的类名，并按开关决定是否覆盖字段/方法名。
pub fn merge_mappings(
    left: &MappingSet,
    right: &MappingSet,
    merge_classes: bool,
    merge_fields: bool,
    merge_methods: bool,
) -> MappingSet {
    let mut out = left.clone();
    if merge_classes {
        for (obf_cls, right_cls) in &right.classes {
            if let Some(slot) = out.classes.get_mut(obf_cls) {
                *slot = right_cls.clone();
            } else {
                out.classes.insert(obf_cls.clone(), right_cls.clone());
            }
        }
    }
    if merge_fields {
        for (obf_cls, rfields) in &right.fields {
            let entry = out.fields.entry(obf_cls.clone()).or_default();
            for (obf_f, rf) in rfields {
                entry.insert(obf_f.clone(), rf.clone());
            }
        }
    }
    if merge_methods {
        for (obf_cls, rmethods) in &right.methods {
            let entry = out.methods.entry(obf_cls.clone()).or_default();
            for ((obf_m, obf_d), rm) in rmethods {
                entry.insert((obf_m.clone(), obf_d.clone()), rm.clone());
            }
        }
    }
    out
}
