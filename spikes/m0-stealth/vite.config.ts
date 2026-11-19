import { defineConfig } from "vite";
import { resolve } from "node:path";

export default defineConfig({
  clearScreen: false,
  server: { port: 1420, strictPort: true, host: "127.0.0.1" },
  build: {
    target: "es2022",
    rollupOptions: {
      input: {
        hud: resolve(__dirname, "hud.html"),
        canvas: resolve(__dirname, "canvas.html"),
      },
    },
  },
});
