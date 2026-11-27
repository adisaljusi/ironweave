const { createRequire } = require("node:module");
const path = require("node:path");
const fs = require("node:fs");
const { execFileSync } = require("node:child_process");
const studio = createRequire(path.resolve(__dirname, "../../studio/package.json"));
const { chromium, expect } = studio("@playwright/test");

async function qualify() {
  const [run, cli, evidence] = process.argv.slice(2);
  const browser = await chromium.launch();
  const token = fs.readFileSync(process.env.IRONWEAVE_TOKEN_FILE, "utf8").trim();
  const screenshot = (page, name) =>
    page.screenshot({ path: path.join(evidence, name + ".png"), fullPage: true });
  const record = (command, ...args) => {
    const argv = ["run", command, run, ...args];
    const stdout = execFileSync(cli, argv, { encoding: "utf8", timeout: 20000 });
    if (stdout.includes(token)) throw new Error("CLI disclosed fixture credential");
    console.log("$ ironweave " + argv.join(" ") + "\n" + stdout.trim() + "\nexit 0");
    return JSON.parse(stdout);
  };
  try {
    const page = await browser.newPage({ viewport: { width: 1280, height: 900 } });
    await page.goto(process.env.IRONWEAVE_URL + "/studio?run=" + encodeURIComponent(run));
    await page.getByLabel("Access token").fill(token);
    await page.getByRole("button", { name: "Connect", exact: true }).press("Enter");
    const status = page.locator("#run-status");
    const id = page.locator("#run-id");
    const args = page.getByLabel("Tool arguments");
    await expect(status).toHaveText("paused", { timeout: 20000 });
    await expect(id).toHaveText(run);
    await expect(page.getByText("Pending review", { exact: true })).toBeVisible();
    await expect(args).toBeVisible();
    const proposed = JSON.parse(await args.inputValue());
    expect(proposed).toEqual({ order: "A-104", note: "leave at front desk" });
    const policy = JSON.parse(await page.locator("#state").innerText()).policy;
    expect(policy).toEqual({
      citation: { source_id: "delivery", chunk_id: "bytes-40-95" },
      text: "Delivery note changes require approval before dispatch.",
      metadata: { edition: "1" },
    });
    await screenshot(page, "pending");
    await page.setViewportSize({ width: 390, height: 844 });
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(390);
    await args.focus();
    await page.keyboard.press("Tab");
    await expect(page.getByRole("button", { name: "Approve", exact: true })).toBeFocused();
    await screenshot(page, "pending-narrow");
    const reconnect = page.getByRole("button", { name: "Reconnect", exact: true });
    await reconnect.press("Enter");
    await expect(page.getByRole("status")).toContainText("Recovered current run state.");
    await expect(status).toHaveText("paused");
    const pending = record("status");
    expect(pending.run).toBe(run);
    expect(pending.status).toBe("paused");
    expect(pending.interrupt.call.arguments).toEqual(proposed);
    await expect(page.locator("#call").getByText(pending.interrupt.interrupt, { exact: true })).toBeVisible();
    console.log("Studio observed", run, "paused", JSON.stringify(proposed), "at 390px after reconnect");
    record("approve", "--interrupt", pending.interrupt.interrupt, "--revision", String(pending.interrupt.revision));
    await expect(status).toHaveText("completed", { timeout: 20000 });
    await expect(id).toHaveText(run);
    await screenshot(page, "completed");
    const cliFinal = record("status");
    expect(cliFinal.run).toBe(run);
    expect(cliFinal.status).toBe("completed");
    fs.writeFileSync(path.join(evidence, "studio.json"), JSON.stringify({
      chromium: browser.version(), run: await id.innerText(), status: await status.innerText(),
      pendingArguments: proposed, policy, cliFinal,
    }, null, 2) + "\n");
  } finally {
    await browser.close();
  }
}
qualify().catch((error) => { console.error(error.message); process.exitCode = 1; });
