import { invoke } from "@tauri-apps/api/core";
import { toast } from "./toast.svelte";
import { instancesState, session } from "../store.svelte";

export type RoomSession = {
  role: "host" | "guest";
  inviteCode: string;
  hostPort: number;
  localPort: number;
  joinAddress: string;
  relayPeer: string;
  relayPeers?: string[];
  networkName: string;
};

export type LanPortProbe = {
  detected: boolean;
  port: number | null;
  source?: "udp-multicast" | "latest.log" | "none";
  motd?: string | null;
  logPath: string | null;
  hint: string;
};

export type MpStatus = {
  coreInstalled: boolean;
  coreVersion: string | null;
  corePath: string;
  running: boolean;
  scanning?: boolean;
  lanBroadcasting?: boolean;
  mcHealth?: "idle" | "waiting" | "healthy" | "lost";
  relayCount?: number;
  pid: number | null;
  peers: number;
  forwarded: boolean;
  session: RoomSession | null;
  error: string | null;
  logTail: string[];
};

export type MpConfig = {
  peer: string;
  networkName: string;
  networkSecret: string;
  hostVip: string;
  gamePort: number;
  localPort: number;
  enableUdp: boolean;
};

/* 联机配置持久化（quartz.mp.v1）：节点/网络名/密码/房主 IP/端口 */
const MP_CFG_KEY = "quartz.mp.v1";
export function loadMpConfig(): MpConfig {
  try {
    const raw = localStorage.getItem(MP_CFG_KEY);
    if (raw) {
      const p = JSON.parse(raw) as Partial<MpConfig>;
      return {
        peer: String(p.peer ?? "tcp://public.easytier.top:11010"),
        networkName: String(p.networkName ?? ""),
        networkSecret: String(p.networkSecret ?? ""),
        hostVip: String(p.hostVip ?? "10.144.144.1"),
        gamePort: Number(p.gamePort ?? 25565) || 25565,
        localPort: Number(p.localPort ?? 25565) || 25565,
        enableUdp: Boolean(p.enableUdp ?? false),
      };
    }
  } catch {
    /* 损坏即回默认 */
  }
  return {
    peer: "tcp://public.easytier.top:11010",
    networkName: "",
    networkSecret: "",
    hostVip: "10.144.144.1",
    gamePort: 25565,
    localPort: 25565,
    enableUdp: false,
  };
}

function saveMpConfig(cfg: MpConfig) {
  try {
    localStorage.setItem(MP_CFG_KEY, JSON.stringify(cfg));
  } catch {
    /* 隐身模式等场景忽略 */
  }
}

export const mpState = $state({
  status: null as MpStatus | null,
  cfg: loadMpConfig(),
  enabled: false,
  busy: false,
  lanProbe: null as LanPortProbe | null,
});

export async function refreshMultiplayer() {
  try {
    mpState.status = await invoke<MpStatus>("multiplayer_status");
    mpState.enabled = mpState.status.running;
  } catch {
    /* 演示外环境缺失时静默 */
  }
}

export async function mpDetectLanPort(): Promise<LanPortProbe | null> {
  mpState.busy = true;
  try {
    const probe = await invoke<LanPortProbe>("multiplayer_detect_lan_port", {
      instanceId: instancesState.selectedId ?? null,
    });
    mpState.lanProbe = probe;
    if (probe.detected && probe.port) {
      toast(`已自动检测到局域网端口 ${probe.port}`, "ok");
    } else {
      toast(probe.hint, "");
    }
    return probe;
  } catch (e) {
    toast(`端口检测失败：${e}`, "err");
    return null;
  } finally {
    mpState.busy = false;
  }
}

export async function mpCreateRoom(port?: number): Promise<RoomSession | null> {
  if (mpState.busy) return null;
  mpState.busy = true;
  try {
    const res = await invoke<{ session: RoomSession; status: MpStatus }>("multiplayer_create_room", {
      port: port ?? mpState.lanProbe?.port ?? null,
      relayPeer: mpState.cfg.peer?.trim() || null,
      instanceId: instancesState.selectedId ?? null,
    });
    mpState.status = res.status;
    mpState.enabled = res.status.running;
    toast(`房间已创建，联机码：${res.session.inviteCode}`, "ok");
    return res.session;
  } catch (e) {
    toast(`创建房间失败：${e}`, "err");
    return null;
  } finally {
    mpState.busy = false;
  }
}

export async function mpStartAutoScan(): Promise<void> {
  if (mpState.busy) return;
  mpState.busy = true;
  try {
    mpState.status = await invoke<MpStatus>("multiplayer_start_auto_scan", {
      relayPeer: mpState.cfg.peer?.trim() || null,
      instanceId: instancesState.selectedId ?? null,
    });
    toast("已开启自动等待开房：请进游戏点击「对局域网开放」，检测到后将自动建房", "ok");
  } catch (e) {
    toast(`开启自动等待失败：${e}`, "err");
  } finally {
    mpState.busy = false;
  }
}

export async function mpCancelAutoScan(): Promise<void> {
  try {
    mpState.status = await invoke<MpStatus>("multiplayer_cancel_auto_scan");
    toast("已取消自动等待开房", "");
  } catch (e) {
    toast(String(e), "err");
  }
}

export async function mpJoinRoom(inviteCode: string, localPort?: number): Promise<RoomSession | null> {
  const code = inviteCode.trim();
  if (!code) {
    toast("请先输入好友分享的联机码（如 QZ-XXXX-XXXX）", "err");
    return null;
  }
  if (mpState.busy) return null;
  mpState.busy = true;
  try {
    const res = await invoke<{ session: RoomSession; status: MpStatus }>("multiplayer_join_room", {
      inviteCode: code,
      localPort: localPort ?? null,
      relayPeer: mpState.cfg.peer?.trim() || null,
    });
    mpState.status = res.status;
    mpState.enabled = res.status.running;
    toast(`已加入房间：打开游戏「多人游戏」列表双击进入，或直连 ${res.session.joinAddress}`, "ok");
    return res.session;
  } catch (e) {
    toast(`加入房间失败：${e}`, "err");
    return null;
  } finally {
    mpState.busy = false;
  }
}

export async function mpLeaveRoom(): Promise<void> {
  if (mpState.busy) return;
  mpState.busy = true;
  try {
    mpState.status = await invoke<MpStatus>("multiplayer_leave_room");
    mpState.enabled = false;
    toast("已退出当前联机房间", "ok");
  } catch (e) {
    toast(String(e), "err");
  } finally {
    mpState.busy = false;
  }
}

export async function mpStart(): Promise<boolean> {
  const cfg = mpState.cfg;
  if (mpState.busy) return false;
  if (!cfg.networkName.trim()) {
    toast("请先填写网络名称（同一网络必一致）", "err");
    return false;
  }
  mpState.busy = true;
  try {
    saveMpConfig(cfg);
    mpState.status = await invoke<MpStatus>("multiplayer_start", { cfg });
    mpState.enabled = mpState.status.running;
    toast(
      mpState.status.running
        ? `联机已启用：游戏内直连 127.0.0.1:${cfg.localPort}`
        : "联机内核启动失败（见状态行）",
      mpState.status.running ? "ok" : "err",
    );
    return mpState.status.running;
  } catch (e) {
    toast(String(e), "err");
    return false;
  } finally {
    mpState.busy = false;
  }
}

export async function mpStop() {
  mpState.enabled = false;
  try {
    await invoke("multiplayer_stop");
    toast("联机已停用", "");
  } catch (e) {
    toast(String(e), "err");
  } finally {
    void refreshMultiplayer();
  }
}

export async function mpToggle(): Promise<void> {
  if (mpState.enabled) {
    await mpStop();
    return;
  }
  await mpStart();
}

/* 联机内核日志尾部（分享排查） */
export async function mpShareLogs() {
  try {
    const lines = await invoke<string[]>("multiplayer_log_tail", { max: 60 });
    const text = lines.join("\n");
    if (!text.trim()) {
      toast("暂无联机日志", "err");
      return;
    }
    await navigator.clipboard?.writeText(text).catch(() => {});
    toast(`联机日志已复制（${lines.length} 行），可粘贴分享排查`, "ok");
  } catch (e) {
    toast(String(e), "err");
  }
}

