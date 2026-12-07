export const isTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

export class ApiError extends Error {}

export async function api<T = any>(cmd: string, args: Record<string, unknown> = {}): Promise<T> {
  if (isTauri) {
    const { invoke } = await import("@tauri-apps/api/core");
    try {
      return await invoke<T>("api", { cmd, args });
    } catch (e) {
      throw new ApiError(String(e));
    }
  }
  const r = await fetch(`/api/${cmd}`, { method: "POST", body: JSON.stringify(args) });
  const j = await r.json();
  if (!j.ok) throw new ApiError(j.error);
  return j.data as T;
}

export async function syncNow(): Promise<any> {
  if (isTauri) {
    const { invoke } = await import("@tauri-apps/api/core");
    try {
      return await invoke("sync_now");
    } catch (e) {
      throw new ApiError(String(e));
    }
  }
  return api("plaid.sync");
}

export async function openUrl(url: string) {
  if (isTauri) {
    const { openUrl } = await import("@tauri-apps/plugin-opener");
    await openUrl(url);
  } else {
    window.open(url, "_blank");
  }
}

export async function onBackendEvent(name: string, cb: (payload: any) => void): Promise<() => void> {
  if (!isTauri) return () => {};
  const { listen } = await import("@tauri-apps/api/event");
  return listen(name, (e) => cb(e.payload));
}

export async function autostart(enabled?: boolean): Promise<boolean | null> {
  if (!isTauri) return null;
  const { invoke } = await import("@tauri-apps/api/core");
  if (enabled === undefined) return invoke<boolean>("get_autostart");
  return invoke<boolean>("set_autostart", { enabled });
}

export function fileToBase64(file: Blob): Promise<string> {
  return new Promise((resolve, reject) => {
    const r = new FileReader();
    r.onload = () => resolve(String(r.result).split(",")[1] ?? "");
    r.onerror = () => reject(r.error);
    r.readAsDataURL(file);
  });
}
