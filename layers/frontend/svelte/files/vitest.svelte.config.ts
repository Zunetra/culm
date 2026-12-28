import { fileURLToPath } from "node:url";

import { svelte } from "@sveltejs/vite-plugin-svelte";
import { defineConfig } from "vitest/config";

function fromRoot(path: string): string {
  return fileURLToPath(new URL(path, import.meta.url));
}

export default defineConfig({
  plugins: [svelte()],
  resolve: {
    conditions: ["browser"],
    alias: {
      "$app-routes": fromRoot("./routes"),
      "$app/env/public": fromRoot("./test/env-public.stub.ts"),
    },
  },
  test: {
    environment: "jsdom",
    globals: false,
    include: ["test/**/*.spec.ts"],
  },
});
