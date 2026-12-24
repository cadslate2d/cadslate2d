import { defineConfig } from "@playwright/test";
import base from "./playwright.config";

// Pictures for the tutorial's pages, not tests: taken on demand by
// `scripts/tutorial-shots.sh`, from a production bundle, in Chromium.
export default defineConfig({
  ...base,
  testDir: "shots",
  testMatch: "**/*.shots.ts",
  outputDir: "test-results/shots",
  workers: 3,
  reporter: "list",
  projects: base.projects?.filter((project) => project.name === "chromium") ?? [],
});
