/**
 * Registers the minimal privacy-safe PWA service worker in web deployments
 * (HTTPS via Tailscale Serve or localhost). Skipped in Tauri desktop/mobile
 * runtimes and dev mode.
 */
export function registerCustomPwa(isTauriRuntime: boolean): void {
  if (isTauriRuntime || import.meta.env.DEV) {
    return;
  }
  if (typeof window === "undefined" || !("serviceWorker" in navigator)) {
    return;
  }
  window.addEventListener("load", () => {
    void navigator.serviceWorker.register("/sw.js").catch(() => {
      // Non-fatal: PWA still works via manifest.json on iOS/Android.
    });
  });
}
