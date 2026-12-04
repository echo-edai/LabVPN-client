/// <reference types="vite/client" />

declare const __APP_VERSION__: string;

interface Window {
  __TAURI_INTERNALS__?: unknown;
  __LABVPN_MOCK__?: boolean;
}
