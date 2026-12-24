import { defineConfig } from "vitest/config";

const at = (path: string) => new URL(path, import.meta.url).pathname;

export default defineConfig({ resolve: { alias: { "@": at("./src"), "server-only": at("./test/empty.ts") } } });
