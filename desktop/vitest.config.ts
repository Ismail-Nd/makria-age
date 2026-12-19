import { defineConfig } from "vitest/config";

// Node 26 exposes a storage getter without a backing file. Let happy-dom
// own browser state in test workers instead of sharing it between suites.
if (Number(process.versions.node.split(".")[0]) >= 26) {
  process.env.NODE_OPTIONS = [process.env.NODE_OPTIONS, "--no-experimental-webstorage"].filter(Boolean).join(" ");
}

export default defineConfig({
  test: {
    environment: "node",
    include: ["src/**/*.test.ts"],
  },
});
