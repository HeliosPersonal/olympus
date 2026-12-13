import { defineConfig, loadEnv } from "vite";
import tailwind from "@tailwindcss/vite";
import { portalApi } from "./src/server/portal-api.js";
export default defineConfig(({ mode }) => {
  const setup = (server) => {
    server.middlewares.use(
      portalApi(
        { ...loadEnv(mode, process.cwd(), ""), ...process.env },
        (close) => server.httpServer?.once("close", close),
      ),
    );
  };
  return {
    plugins: [
      tailwind(),
      {
        name: "flux-api",
        configureServer: setup,
        configurePreviewServer: setup,
      },
    ],
    server: { host: "127.0.0.1", port: 4173, strictPort: true },
  };
});
