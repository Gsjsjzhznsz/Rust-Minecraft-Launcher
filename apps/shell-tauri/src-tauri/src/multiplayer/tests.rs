//! 多人联机（陶瓦 Scaffolding v2 + EasyTier + LAN 探测 + 邀请码）单元测试。

use super::*;
use super::lan::QUARTZ_FAKE_SERVER_MOTD_PREFIX;
use super::relay::HOST_LOOPBACK_MAPPED_IP;
use std::io::Read;
use easytier::common::config::ConfigLoader;


#[test]
fn invite_code_roundtrip_and_validation() {
    let code = generate_invite_code_v2(0x7B3E1, 54321, 0x12_3456_789A);
    assert!(code.starts_with("QZ-"));
    assert_eq!(code.len(), 22); // QZ-XXXX-XXXX-XXXX-XXXX

    let parsed = parse_invite_code(&code).expect("valid v2 invite code");
    assert_eq!(parsed.room_id, 0x7B3E1);
    assert_eq!(parsed.host_port, 54321);
    assert_eq!(parsed.canonical_code, code);
    assert!(parsed.network_secret.starts_with("qz2-"));

    // 相同 room_id + host_port 但不同独立密钥必须派生完全不同的 network_secret（杜绝由 network_name 反推密码）
    let code_b = generate_invite_code_v2(0x7B3E1, 54321, 0xFE_DCBA_9876);
    let parsed_b = parse_invite_code(&code_b).expect("valid v2 invite code b");
    assert_eq!(parsed_b.network_name, parsed.network_name);
    assert_ne!(parsed_b.network_secret, parsed.network_secret);

    // 支持小写、去掉前缀和短横线
    let relaxed = code.strip_prefix("QZ-").unwrap().replace('-', "").to_lowercase();
    let parsed2 = parse_invite_code(&relaxed).expect("relaxed invite code");
    assert_eq!(parsed2, parsed);

    // 篡改单字符应被校验和拦截
    let mut tampered = code.clone().into_bytes();
    tampered[4] = if tampered[4] == b'A' { b'B' } else { b'A' };
    assert!(parse_invite_code(&String::from_utf8(tampered).unwrap()).is_err());
}

#[test]
fn extract_lan_port_from_cn_and_en_logs() {
    assert_eq!(
        extract_lan_port_from_log("[12:00:01] [Render thread/INFO]: 本地游戏已在端口 54321 上开启\n"),
        Some(54321)
    );
    assert_eq!(
        extract_lan_port_from_log("[12:00:02] [Server thread/INFO]: Local game hosted on port 41982\n"),
        Some(41982)
    );
    // MC 26.x 实机日志格式（英文 / 简体中文聊天行 / 繁体中文 / IP:端口）
    assert_eq!(
        extract_lan_port_from_log("[12:00:03] [Server thread/INFO]: Published LAN server on port 65488\n"),
        Some(65488)
    );
    assert_eq!(
        extract_lan_port_from_log("[12:00:04] [Render thread/INFO]: [CHAT] 此世界现已对局域网开放。端口号为[65488]\n"),
        Some(65488)
    );
    assert_eq!(
        extract_lan_port_from_log("[12:00:05] [Render thread/INFO]: 本機遊戲已在連接埠 51234 上開啟\n"),
        Some(51234)
    );
    assert_eq!(
        extract_lan_port_from_log("[12:00:06] [Server thread/INFO]: Local game hosted on 0.0.0.0:54321\n"),
        Some(54321)
    );
    assert_eq!(
        extract_lan_port_from_log("[12:00:07] [Server thread/INFO]: Local game hosted on *:49152\n"),
        Some(49152)
    );
    assert_eq!(
        extract_lan_port_from_log("[12:00:08] [Server thread/INFO]: Local game hosted on port [38888]\n"),
        Some(38888)
    );
}

#[test]
fn relay_precheck_prioritizes_reachable_and_fails_fast_when_all_down() {
    // 启动一个本机临时 TCP 监听模拟可达中继
    let listener = TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0)).unwrap();
    let good_port = listener.local_addr().unwrap().port();
    // 找一个已关闭的本机端口模拟不可达中继
    let dead_port = {
        let tmp = TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0)).unwrap();
        tmp.local_addr().unwrap().port()
    };

    let mixed = vec![
        format!("tcp://127.0.0.1:{dead_port}"),
        format!("tcp://127.0.0.1:{good_port}"),
    ];
    let (ordered, ok_count) =
        precheck_relay_peers(&mixed, Duration::from_millis(500)).expect("one peer reachable");
    assert_eq!(ok_count, 1);
    assert_eq!(ordered[0], format!("tcp://127.0.0.1:{good_port}"));
    assert_eq!(ordered.len(), 2);

    // 全部不可达时应快速失败并返回中文错误
    let all_dead = vec![format!("tcp://127.0.0.1:{dead_port}")];
    let err = precheck_relay_peers(&all_dead, Duration::from_millis(400)).unwrap_err();
    assert!(err.contains("无法连接任何公共中继节点"));
}

#[test]
fn parse_lan_advertisement_and_filter_self() {
    assert_eq!(
        parse_lan_advertisement("[MOTD]Steve - 新的世界[/MOTD][AD]51234[/AD]"),
        Some(("Steve - 新的世界".to_string(), 51234))
    );
    // 必须过滤掉 Quartz 自身发出的假服务器广播，避免房主自扫自连
    assert_eq!(
        parse_lan_advertisement(&format!(
            "[MOTD]{QUARTZ_FAKE_SERVER_MOTD_PREFIX} (QZ-7K4M-9P2X)[/MOTD][AD]25565[/AD]"
        )),
        None
    );
    assert_eq!(parse_lan_advertisement("[MOTD]Bad[/MOTD][AD]0[/AD]"), None);
}

#[test]
fn resolve_multi_relay_peers_dedup_and_fallback() {
    let peers = resolve_relay_peers(
        Some("tcp://my.relay.example:11010, tcp://public.easytier.top:11010\ninvalid-entry"),
        true,
    );
    assert_eq!(peers[0], "tcp://my.relay.example:11010");
    assert!(peers.len() >= DEFAULT_RELAY_PEERS.len() + 1);
    assert_eq!(
        peers.iter().filter(|p| *p == "tcp://public.easytier.top:11010").count(),
        1
    );
}

#[test]
fn host_and_guest_optimized_toml_parse_cleanly() {
    let peers = resolve_relay_peers(None, true);
    let host_toml = build_host_toml("quartz-lan-7b3e1", "qz-sec-1", &peers);
    let host_loader = TomlConfigLoader::new_from_str(&host_toml).expect("host toml valid");
    let host_flags = host_loader.get_flags();
    assert!(host_flags.no_tun);
    assert!(host_flags.latency_first);
    assert!(!host_flags.enable_kcp_proxy);
    assert!(host_flags.disable_kcp_input);
    assert!(host_flags.multi_thread);

    let guest_cfg = MpConfig {
        peer: DEFAULT_RELAY_PEER.to_string(),
        network_name: "quartz-lan-7b3e1".to_string(),
        network_secret: "qz-sec-1".to_string(),
        host_vip: HOST_LOOPBACK_MAPPED_IP.to_string(),
        game_port: 54321,
        local_port: 54321,
        enable_udp: true,
    };
    let guest_toml = build_easytier_toml_with_peers(&guest_cfg, &peers);
    let guest_loader = TomlConfigLoader::new_from_str(&guest_toml).expect("guest toml valid");
    let guest_flags = guest_loader.get_flags();
    assert!(guest_flags.latency_first);
    assert!(!guest_flags.enable_kcp_proxy);
    assert!(guest_flags.disable_kcp_input);
}

#[test]
fn mc_legacy_ping_probe_works() {
    let listener = TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let handle = std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut req = [0u8; 1];
            if stream.read_exact(&mut req).is_ok() && req[0] == 0xFE {
                let _ = stream.write_all(&[0xFF, 0x00, 0x01]);
            }
        }
    });
    assert!(probe_mc_tcp_ping(port, Duration::from_secs(2)));
    let _ = handle.join();
}

#[test]
fn terracotta_invite_code_roundtrip_and_chat_extraction() {
    let tc = scaffolding::generate_terracotta_code();
    assert!(tc.code.starts_with("U/"));
    assert_eq!(tc.code.len(), 21); // U/XXXX-XXXX-XXXX-XXXX
    assert!(tc.network_name.starts_with("scaffolding-mc-"));
    assert_eq!(tc.network_secret.len(), 9); // XXXX-XXXX

    // 直接粘贴整段聊天消息也能自动提取陶瓦联机码（含小写和 O/I 容错）
    let chat_msg = format!("快来玩！房间码：{} 记得进多人游戏", tc.code.to_lowercase());
    let parsed = scaffolding::parse_terracotta_code(&chat_msg).expect("should parse from chat");
    assert_eq!(parsed, tc);

    // 篡改一个字符后（大概率破坏 % 7 == 0）或非法前缀应失败
    assert!(scaffolding::parse_terracotta_code("U/INVALID-CODE").is_none());
}

#[test]
fn terracotta_scaffolding_server_client_protocol_roundtrip() {
    let server = ScaffoldingServer::start(54321, Some("TestHost".into())).unwrap();
    let mut cli = ScaffoldingClient::connect(
        IpAddr::V4(Ipv4Addr::LOCALHOST),
        server.port(),
        Duration::from_secs(2),
    )
    .unwrap();
    assert!(cli.verify_ping());
    assert_eq!(cli.fetch_server_port(), Some(54321));
    assert!(cli.send_player_ping("mid-guest-1", "Steve", "HMCL 3.6"));
    let (status, list_bytes) = cli.call("c:player_profiles_list", &[]).unwrap();
    assert_eq!(status, 0);
    let list: serde_json::Value = serde_json::from_slice(&list_bytes).unwrap();
    let arr = list.as_array().unwrap();
    assert_eq!(arr.len(), 2);
    assert_eq!(arr[0]["kind"], "HOST");
    assert_eq!(arr[1]["name"], "Steve");
    assert_eq!(arr[1]["kind"], "GUEST");
    server.stop();
}

#[test]
fn terracotta_host_and_guest_toml_parse_cleanly() {
    let tc = scaffolding::generate_terracotta_code();
    let peers = resolve_relay_peers(None, true);
    let host_toml = build_terracotta_host_toml(&tc.network_name, &tc.network_secret, 34567, 54321, &peers);
    let host_loader = TomlConfigLoader::new_from_str(&host_toml).expect("terracotta host toml valid");
    assert!(host_loader.get_flags().no_tun);
    assert_eq!(host_loader.get_hostname(), "scaffolding-mc-server-34567");

    let guest_toml = build_terracotta_guest_toml(&tc.network_name, &tc.network_secret, &peers);
    let guest_loader = TomlConfigLoader::new_from_str(&guest_toml).expect("terracotta guest toml valid");
    assert!(guest_loader.get_flags().no_tun);
}
