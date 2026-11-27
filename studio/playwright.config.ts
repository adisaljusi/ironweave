import { defineConfig } from "@playwright/test";
import path from "node:path";

const evidence = path.resolve(
  "../.omo/evidence/ironweave-platform/task-20-browser",
);
export default defineConfig({
  testDir: "./tests",
  timeout: 90_000,
  workers: 1,
  outputDir: path.join(evidence, "results"),
  reporter: [
    ["list"],
    ["json", { outputFile: path.join(evidence, "report.json") }],
  ],
  projects: [
    {
      name: "chromium",
      use: { browserName: "chromium", viewport: { width: 1280, height: 900 } },
    },
  ],
});
