import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// Запуск внешнего адреса нужен только для разработки с мобильных устройств;
// обычная разработка панели ведётся на локальном dev-сервере Tauri.
const host = process.env.TAURI_DEV_HOST;

export default defineConfig(async () => ({
  plugins: [react()],
  // Очистку терминала оставляем Tauri, чтобы не затирать его вывод.
  clearScreen: false,
  // Временные файлы кэша Vite кладём в target/, который игнорирует наблюдатель
  // `tauri dev`: иначе создание node_modules/.vite-temp перезапускает панель
  // (и вместе с ней окно сцены) прямо при старте.
  cacheDir: "../target/vite-cache",
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host ? { protocol: "ws", host, port: 1421 } : undefined,
    watch: {
      // Сборку Rust-панели ведёт Tauri; за ней следить не нужно.
      ignored: ["**/src-tauri/**"],
    },
  },
}));
