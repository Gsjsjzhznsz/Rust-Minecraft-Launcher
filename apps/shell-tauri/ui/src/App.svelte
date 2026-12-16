<script lang="ts">
  import { onMount } from "svelte";
  import Backdrop from "./lib/components/Backdrop.svelte";
  import Toasts from "./lib/components/Toasts.svelte";
  import DiagBanner from "./lib/components/DiagBanner.svelte";
  import Shell from "./lib/components/Shell.svelte";
  import { boot, refreshPermission } from "./lib/store.svelte";
  import { installI18n } from "./lib/i18n";
  import { bootPlugins } from "./lib/plugins/plugin-manager.svelte";

  onMount(async () => {
    installI18n();
    void bootPlugins();
    await boot();
    // 授权后回到应用时自动重检权限（覆盖从系统设置返回的场景）
    document.addEventListener("visibilitychange", () => {
      if (document.visibilityState === "visible") void refreshPermission();
    });
    window.addEventListener("focus", () => void refreshPermission());
  });
</script>

<Backdrop />
<DiagBanner />

<Shell />

<Toasts />
