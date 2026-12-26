import { defineConfig } from "vite";
import vue from "@vitejs/plugin-vue";

export default defineConfig({
  plugins: [vue()],
  clearScreen: false,
  server: { port: 1420, strictPort: true, watch: { ignored: ["**/src-tauri/**", "**/site/**"] } },
  // The oldest web views the app runs in: WebKit on macOS 10.15 to 12, WebView2
  build: { target: ["safari15", "chrome105"] },
});
