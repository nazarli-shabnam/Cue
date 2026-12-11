import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";
import { resolve } from "node:path";

export default defineConfig({
  plugins: [react(), tailwindcss()],
  clearScreen: false,
  server: { port: 1420, strictPort: true, host: "127.0.0.1" },
  build: {
    target: "es2022",
    rollupOptions: {
      input: {
        hud: resolve(__dirname, "hud.html"),
        canvas: resolve(__dirname, "canvas.html"),
        companion: resolve(__dirname, "companion.html"),
      },
    },
  },
});
