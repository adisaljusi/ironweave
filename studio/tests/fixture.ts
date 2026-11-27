import { test as base, expect, type Page } from "@playwright/test";
import { spawn } from "node:child_process";
import { createInterface } from "node:readline";
import { once } from "node:events";

type Service = {
  base: string;
  run: string;
  command: (command: "expire" | "audit" | "window") => Promise<string>;
};

export const test = base.extend<{ service: Service }>({
  service: async ({}, use) => {
    const child = spawn(
      "cargo",
      [
        "test",
        "--locked",
        "-p",
        "ironweave-server",
        "--test",
        "studio_api",
        "--",
        "--ignored",
        "--exact",
        "browser_service",
        "--nocapture",
      ],
      {
        cwd: "..",
        env: {
          ...process.env,
          IRONWEAVE_TEST_POSTGRES_URL:
            process.env.IRONWEAVE_TEST_POSTGRES_URL ??
            "postgres://ironweave:ironweave@127.0.0.1:55432/ironweave_test",
        },
        stdio: ["pipe", "pipe", "inherit"],
      },
    );
    const closed = once(child, "close");
    const lines = createInterface({ input: child.stdout })[
      Symbol.asyncIterator
    ]();
    async function read(marker: string) {
      for (;;) {
        const next = await lines.next();
        if (next.done)
          throw new Error("Fixture stopped while waiting for " + marker);
        const pos = next.value.indexOf(marker);
        if (pos >= 0) return next.value.slice(pos + marker.length).trim();
      }
    }
    try {
      const ready = JSON.parse(await read("STUDIO_READY "));
      await use({
        ...ready,
        command: async (command) => {
          child.stdin.write(command + "\n");
          const marker = {
            audit: "AUDIT",
            expire: "EXPIRED",
            window: "WINDOW",
          }[command];
          return read("STUDIO_" + marker);
        },
      });
    } finally {
      child.stdin.end();
      const [code] = await closed;
      expect(code, "fixture teardown").toBe(0);
    }
  },
});

export async function connect(page: Page, service: Service, token = "a") {
  await page.goto(service.base + "/studio?run=" + service.run);
  await page.getByLabel("Access token").fill(token);
  await page.getByRole("button", { name: "Connect", exact: true }).click();
}
