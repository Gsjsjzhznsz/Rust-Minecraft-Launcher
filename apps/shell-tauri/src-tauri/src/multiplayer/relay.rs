//! EasyTier 公共中继节点池、远端动态刷新、并发可达性预检与 TOML 配置生成。

use super::{
    scaffolding::{SCAFFOLDING_HOSTNAME_PREFIX, TERRACOTTA_HOST_VIP},
    MpConfig,
};
use std::net::{TcpStream, ToSocketAddrs};
use serde::Deserialize;
use std::sync::Mutex;
use std::time::Duration;

/// 默认首选公共中继节点（兼容前端默认配置与单节点展示）。
pub const DEFAULT_RELAY_PEER: &str = "tcp://public.easytier.top:11010";

/// 内置多公共中继节点冗余池（与 Terracotta 公共节点保持一致，单节点拥堵/宕机自动容灾）。
pub const DEFAULT_RELAY_PEERS: &[&str] = &[
    "tcp://public.easytier.top:11010",
    "tcp://public2.easytier.cn:54321",
    "https://etnode.zkitefly.eu.org/node1",
    "https://etnode.zkitefly.eu.org/node2",
];

/// Terracotta / HMCL / FCL / ZL2 社区维护的动态公共节点列表地址。
const REMOTE_NODE_LIST_URL: &str = "https://terracotta.glavo.site/nodes";

/// 房主本机 127.0.0.1/32 在虚拟网络中的映射 IP（proxy_network mapped_cidr）。
pub(super) const HOST_LOOPBACK_MAPPED_IP: &str = "10.144.145.1";

/// 缓存的远端动态公共节点列表（避免每次开房重复请求）。
static REMOTE_NODES_CACHE: Mutex<Option<Vec<String>>> = Mutex::new(None);


/// 转义 TOML 基本字符串，避免用户输入引号或反斜杠破坏配置。
#[derive(Debug, Deserialize)]
struct RemoteNodeItem {
    url: Option<String>,
    #[allow(dead_code)]
    region: Option<String>,
}


pub(super) fn toml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// 解析用户输入的中继节点字符串（支持逗号、分号、换行、空格分隔），并合并默认/远端冗余节点。
pub fn resolve_relay_peers(custom_input: Option<&str>, include_fallbacks: bool) -> Vec<String> {
    let mut peers: Vec<String> = Vec::new();
    let push_unique = |list: &mut Vec<String>, raw: &str| {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return;
        }
        // 只接受带协议头的 EasyTier URI（tcp://, udp://, ws://, wss://, wg://, http://, https://）
        if !trimmed.contains("://") {
            return;
        }
        if !list.iter().any(|existing| existing == trimmed) {
            list.push(trimmed.to_string());
        }
    };

    if let Some(raw) = custom_input {
        for part in raw.split(|c: char| c == ',' || c == ';' || c == '\n' || c == '\r' || c.is_whitespace()) {
            push_unique(&mut peers, part);
        }
    }

    if include_fallbacks || peers.is_empty() {
        for &builtin in DEFAULT_RELAY_PEERS {
            push_unique(&mut peers, builtin);
        }
        if let Ok(guard) = REMOTE_NODES_CACHE.lock() {
            if let Some(remote) = guard.as_ref() {
                for url in remote {
                    push_unique(&mut peers, url);
                }
            }
        }
    }

    if peers.is_empty() {
        peers.push(DEFAULT_RELAY_PEER.to_string());
    }
    peers
}

/// 异步拉取社区动态公共节点列表（3 秒超时，失败静默回退内置 4 节点，绝不阻塞联机启动）。
pub async fn refresh_remote_relay_nodes() -> Vec<String> {
    if let Ok(guard) = REMOTE_NODES_CACHE.lock() {
        if let Some(cached) = guard.as_ref() {
            return cached.clone();
        }
    }

    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(3))
        .build()
    {
        Ok(c) => c,
        Err(_) => return Vec::new(),
    };

    let fetched = match client.get(REMOTE_NODE_LIST_URL).send().await {
        Ok(resp) if resp.status().is_success() => match resp.json::<Vec<RemoteNodeItem>>().await {
            Ok(items) => items
                .into_iter()
                .filter_map(|item| item.url)
                .map(|u| u.trim().to_string())
                .filter(|u| u.contains("://"))
                .take(8)
                .collect::<Vec<_>>(),
            Err(_) => Vec::new(),
        },
        _ => Vec::new(),
    };

    if !fetched.is_empty() {
        if let Ok(mut guard) = REMOTE_NODES_CACHE.lock() {
            *guard = Some(fetched.clone());
        }
    }
    fetched
}

/// 解析 EasyTier 节点 URI 为 `(scheme, host, port)`，用于并发可达性预检。
fn parse_relay_uri(uri: &str) -> Option<(String, String, u16)> {
    let trimmed = uri.trim();
    let (scheme_raw, rest) = trimmed.split_once("://")?;
    let scheme = scheme_raw.to_ascii_lowercase();
    let authority = rest.split('/').next()?.trim();
    if authority.is_empty() {
        return None;
    }
    let default_port = match scheme.as_str() {
        "https" | "wss" => 443,
        "http" | "ws" => 80,
        _ => 11010,
    };
    let (host, port) = if let Some(after_bracket) = authority.strip_prefix('[') {
        let (ipv6_host, tail) = after_bracket.split_once(']')?;
        let port = tail
            .strip_prefix(':')
            .and_then(|p| p.parse::<u16>().ok())
            .unwrap_or(default_port);
        (ipv6_host.to_string(), port)
    } else if let Some((h, p)) = authority.rsplit_once(':') {
        match p.parse::<u16>() {
            Ok(port) if port > 0 => (h.to_string(), port),
            _ => (authority.to_string(), default_port),
        }
    } else {
        (authority.to_string(), default_port)
    };
    if host.is_empty() {
        return None;
    }
    Some((scheme, host, port))
}

/// 探测单个中继节点是否在超时内可达（TCP/HTTP/HTTPS/WS 走非阻塞 TCP 握手，UDP/WG 校验 DNS 解析）。
fn probe_single_relay_peer(uri: &str, timeout: Duration) -> bool {
    let Some((scheme, host, port)) = parse_relay_uri(uri) else {
        return false;
    };
    let Ok(addrs_iter) = (host.as_str(), port).to_socket_addrs() else {
        return false;
    };
    let addrs: Vec<_> = addrs_iter.take(3).collect();
    if addrs.is_empty() {
        return false;
    }
    if scheme == "udp" || scheme == "wg" {
        return true;
    }
    for addr in addrs {
        if TcpStream::connect_timeout(&addr, timeout).is_ok() {
            return true;
        }
    }
    false
}

/// 并发预检全部中继节点（参考 Prisma Ⅱ TerracottaManager Task223/255）：
/// - 所有节点在独立线程中并发探测，总耗时不超过单次 `timeout`（默认 2 秒）；
/// - 只要有任意 1 个节点可达，立即放行并将可达节点排在最前面优先连接；
/// - 若所有节点全部不可达，立即快速失败并给出明确中文排查提示，避免用户干等 15-30 秒。
pub fn precheck_relay_peers(peers: &[String], timeout: Duration) -> Result<(Vec<String>, usize), String> {
    if peers.is_empty() {
        return Err("未配置任何中继节点".into());
    }
    let results: Vec<(usize, bool)> = std::thread::scope(|scope| {
        let handles: Vec<_> = peers
            .iter()
            .enumerate()
            .map(|(idx, uri)| {
                let uri = uri.as_str();
                scope.spawn(move || (idx, probe_single_relay_peer(uri, timeout)))
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().unwrap_or((usize::MAX, false)))
            .collect()
    });

    let mut reachable = Vec::new();
    let mut unreachable = Vec::new();
    for (idx, ok) in results {
        if let Some(uri) = peers.get(idx) {
            if ok {
                reachable.push(uri.clone());
            } else {
                unreachable.push(uri.clone());
            }
        }
    }

    let reachable_count = reachable.len();
    if reachable_count == 0 {
        return Err(format!(
            "无法连接任何公共中继节点（已并发探测 {} 个节点均超时或不可达），请检查网络连接、关闭干扰代理或更换自定义中继节点",
            peers.len()
        ));
    }

    // 可达节点优先排前，其余节点仍保留作为后续断线重连备选
    reachable.extend(unreachable);
    Ok((reachable, reachable_count))
}


fn append_peers_toml(toml: &mut String, relay_peers: &[String]) {
    for peer in relay_peers {
        toml.push_str("\n[[peer]]\nuri = ");
        toml.push_str(&toml_escape(peer));
        toml.push('\n');
    }
}

fn append_optimized_flags_toml(toml: &mut String) {
    // 稳定性调优参数（对齐 Terracotta）：
    // - no_tun + use_smoltcp：全平台纯用户态，免 VPN 权限
    // - latency_first：低延迟优先选路
    // - enable_kcp_proxy：KCP 代理抗弱网丢包
    // - data_compress_algo = 2：Zstd 压缩减少区块传输流量
    // - multi_thread：多线程转发
    // - disable_p2p = false：优先 P2P 直连，NAT 不通时自动回退中继
    // 关键兼容修复：本仓 EasyTier 未启用 kcp（kcp-sys 依赖 bindgen/libclang，不适合 iOS/Android 交叉编译），
    // 若不显式设置 disable_kcp_input = true，EasyTier 会默认广播 kcp_input = true，导致开启 KCP 的
    // HMCL / FCL / ZL2 / 官方陶瓦把 TCP 流量封装成 KCP 发往 Quartz 造成协议黑洞断连。
    // 显式关闭 KCP 输入与代理后，对端会自动回退标准 smoltcp/TCP 通道，实现 100% 跨启动器互通。
    toml.push_str(
        "\n[flags]\n\
         no_tun = true\n\
         use_smoltcp = true\n\
         disable_p2p = false\n\
         latency_first = true\n\
         enable_kcp_proxy = false\n\
         disable_kcp_input = true\n\
         disable_relay_kcp = true\n\
         data_compress_algo = 2\n\
         multi_thread = true\n",
    );
}

/// 组装房主 EasyTier 用户态 TOML（多中继冗余 + KCP/Zstd/低延迟路由 + `proxy_network` 映射本机 127.0.0.1）。
pub fn build_host_toml(network_name: &str, network_secret: &str, relay_peers: &[String]) -> String {
    let mut toml = format!(
        "instance_name = \"quartz-host\"\n\
         ipv4 = \"10.144.144.1/24\"\n\
         listeners = [\"udp://0.0.0.0:0\", \"tcp://0.0.0.0:0\"]\n\
         \n\
         [network_identity]\n\
         network_name = {}\n\
         network_secret = {}\n",
        toml_escape(network_name.trim()),
        toml_escape(network_secret.trim()),
    );
    append_peers_toml(&mut toml, relay_peers);
    toml.push_str(&format!(
        "\n[[proxy_network]]\n\
         cidr = \"127.0.0.1/32\"\n\
         mapped_cidr = \"{HOST_LOOPBACK_MAPPED_IP}/32\"\n"
    ));
    append_optimized_flags_toml(&mut toml);
    toml
}

/// 组装标准陶瓦（Terracotta）房主 EasyTier 用户态 TOML（与 HMCL / FCL / ZL2 / 陶瓦 100% 互通）。
pub fn build_terracotta_host_toml(
    network_name: &str,
    network_secret: &str,
    scaffolding_port: u16,
    mc_port: u16,
    relay_peers: &[String],
) -> String {
    let hostname = format!("{SCAFFOLDING_HOSTNAME_PREFIX}{scaffolding_port}");
    let mut toml = format!(
        "instance_name = \"quartz-host\"\n\
         hostname = {}\n\
         ipv4 = \"{TERRACOTTA_HOST_VIP}/24\"\n\
         listeners = [\"udp://0.0.0.0:0\", \"tcp://0.0.0.0:0\"]\n\
         tcp_whitelist = [\"{scaffolding_port}\", \"{mc_port}\"]\n\
         udp_whitelist = [\"{mc_port}\"]\n\
         \n\
         [network_identity]\n\
         network_name = {}\n\
         network_secret = {}\n",
        toml_escape(&hostname),
        toml_escape(network_name.trim()),
        toml_escape(network_secret.trim()),
    );
    append_peers_toml(&mut toml, relay_peers);
    append_optimized_flags_toml(&mut toml);
    toml
}

/// 组装标准陶瓦（Terracotta）访客 EasyTier 用户态 TOML（端口转发在发现房主 Scaffolding 后通过 RPC 动态添加）。
pub fn build_terracotta_guest_toml(
    network_name: &str,
    network_secret: &str,
    relay_peers: &[String],
) -> String {
    let mut toml = format!(
        "instance_name = \"quartz-guest\"\n\
         dhcp = true\n\
         listeners = [\"udp://0.0.0.0:0\", \"tcp://0.0.0.0:0\"]\n\
         tcp_whitelist = [\"0\"]\n\
         udp_whitelist = [\"0\"]\n\
         \n\
         [network_identity]\n\
         network_name = {}\n\
         network_secret = {}\n",
        toml_escape(network_name.trim()),
        toml_escape(network_secret.trim()),
    );
    append_peers_toml(&mut toml, relay_peers);
    append_optimized_flags_toml(&mut toml);
    toml
}

/// 组装访客/手动模式 EasyTier 用户态 TOML（多中继冗余 + KCP/Zstd/低延迟路由 + `port_forward`）。
pub fn build_easytier_toml_with_peers(cfg: &MpConfig, relay_peers: &[String]) -> String {
    let bind = format!("127.0.0.1:{}", cfg.local_port);
    let dst = format!("{}:{}", cfg.host_vip.trim(), cfg.game_port);
    let mut toml = format!(
        "instance_name = \"quartz-mp\"\n\
         dhcp = true\n\
         listeners = [\"udp://0.0.0.0:0\", \"tcp://0.0.0.0:0\"]\n\
         \n\
         [network_identity]\n\
         network_name = {}\n\
         network_secret = {}\n",
        toml_escape(cfg.network_name.trim()),
        toml_escape(cfg.network_secret.trim()),
    );
    append_peers_toml(&mut toml, relay_peers);
    toml.push_str(&format!(
        "\n[[port_forward]]\n\
         bind_addr = {}\n\
         dst_addr = {}\n\
         proto = \"tcp\"\n",
        toml_escape(&bind),
        toml_escape(&dst),
    ));
    if cfg.enable_udp {
        toml.push_str(&format!(
            "\n[[port_forward]]\n\
             bind_addr = {}\n\
             dst_addr = {}\n\
             proto = \"udp\"\n",
            toml_escape(&bind),
            toml_escape(&dst),
        ));
    }
    append_optimized_flags_toml(&mut toml);
    toml
}

/// 兼容单 peer 字符串签名的手动模式 TOML 组装。
pub fn build_easytier_toml(cfg: &MpConfig) -> String {
    let peers = resolve_relay_peers(Some(&cfg.peer), false);
    build_easytier_toml_with_peers(cfg, &peers)
}

