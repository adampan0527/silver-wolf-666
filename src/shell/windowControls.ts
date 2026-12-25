/** Safe wrapper around Tauri v2 window controls for the frameless titlebar. */
import { getCurrentWindow } from '@tauri-apps/api/window';

export function isTauriDesktop(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

export async function minimizeWindow(): Promise<void> {
  if (!isTauriDesktop()) return;
  try {
    await getCurrentWindow().minimize();
  } catch {
    // Ignore when running outside a Tauri desktop window.
  }
}

export async function toggleMaximizeWindow(): Promise<void> {
  if (!isTauriDesktop()) return;
  try {
    await getCurrentWindow().toggleMaximize();
  } catch {
    // Ignore when running outside a Tauri desktop window.
  }
}

export async function closeWindow(): Promise<void> {
  if (!isTauriDesktop()) return;
  try {
    await getCurrentWindow().close();
  } catch {
    // Ignore when running outside a Tauri desktop window.
  }
}

export function subscribeMaximized(onChange: (maximized: boolean) => void) {
  if (!isTauriDesktop()) return () => {};
  let active = true;
  let unlisten: (() => void) | undefined;
  const win = getCurrentWindow();

  async function sync() {
    try {
      const value = await win.isMaximized();
      if (active) onChange(value);
    } catch {
      // Ignore in non-desktop preview.
    }
  }

  void sync();
  void win
    .onResized(() => {
      void sync();
    })
    .then((fn) => {
      if (active) unlisten = fn;
      else fn();
    })
    .catch(() => {});

  return () => {
    active = false;
    unlisten?.();
  };
}
