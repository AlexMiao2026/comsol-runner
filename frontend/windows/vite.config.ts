import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  // Tauri opens this port while developing, so it may not become another one. Changes in src-tauri are for cargo.
  server: { port: 1430, strictPort: true, watch: { ignored: ["**/src-tauri/**"] } },
  // The window is always drawn by WebView2.
  build: { target: "chrome120" },
});
