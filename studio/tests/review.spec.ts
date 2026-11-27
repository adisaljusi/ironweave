import { expect } from "@playwright/test";
import { test, connect } from "./fixture";

test("edit with the keyboard, compare experiments, and reopen the completed run", async ({
  page,
  service,
}, info) => {
  await connect(page, service);
  await expect(page.getByText("Pending review", { exact: true })).toBeVisible();
  await expect(page.locator("#nodes")).toContainText("lookup");
  await expect(page.locator("#spans")).toContainText("lookup");
  await expect(page.locator("#events")).toContainText("paused");
  await expect(page.locator("#steps")).toContainText("lookup");
  await expect(page.locator("#lag")).toHaveText("0 events");
  await page.getByLabel("Baseline ID").fill("baseline");
  await page.getByLabel("Candidate ID").fill("candidate");
  await page.getByRole("button", { name: "Compare" }).click();
  await expect(page.locator("#comparison")).toContainText(
    "delivery-note · improved · 0 → 100",
  );
  await page.screenshot({
    path: info.outputPath("desktop-light.png"),
    fullPage: true,
  });
  await page.emulateMedia({ colorScheme: "dark" });
  await page.screenshot({
    path: info.outputPath("desktop-dark.png"),
    fullPage: true,
  });
  await page.setViewportSize({ width: 390, height: 844 });
  await page.screenshot({
    path: info.outputPath("phone-dark.png"),
    fullPage: true,
  });
  await page.emulateMedia({ colorScheme: "light" });
  await expect
    .poll(() => page.evaluate(() => document.documentElement.scrollWidth))
    .toBe(390);
  await page.screenshot({
    path: info.outputPath("phone-light.png"),
    fullPage: true,
  });
  const args = page.getByLabel("Tool arguments");
  const original = JSON.parse(await args.inputValue());
  await args.focus();
  await args.press("ControlOrMeta+a");
  await page.keyboard.insertText(
    JSON.stringify({ ...original, note: "side entrance" }),
  );
  await page.keyboard.press("Tab");
  const approve = page.getByRole("button", { name: "Approve", exact: true });
  await expect(approve).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.locator("#run-status")).toHaveText("completed");
  await page.reload();
  await expect(page.getByLabel("Access token")).toBeEmpty();
  await expect(page.locator("#workspace")).toBeEmpty();
  await page.getByLabel("Access token").fill("a");
  await page.getByRole("button", { name: "Connect", exact: true }).click();
  await expect(page.locator("#run-status")).toHaveText("completed");
  await expect(page.locator("#run-id")).toHaveText(service.run);
  await page.getByText("Effect receipts").click();
  await expect(page.locator("#receipts")).toContainText("side entrance");
  await expect(page.locator("#spans")).toContainText("change");
  expect(JSON.parse(await service.command("audit"))).toEqual({
    notes: ["side entrance"],
    mutations: 1,
    followups: 1,
  });
  await page.screenshot({
    path: info.outputPath("completed.png"),
    fullPage: true,
  });
});

test("stale tab receives a conflict, stream recovers a snapshot and revoked access clears the desk", async ({
  page,
  context,
  service,
}) => {
  // Drop only the stale tab's stream. Its HTTP control channel stays connected.
  await page.route("**/events?*", (route) => route.abort("connectionreset"));
  await connect(page, service);
  await expect(page.getByText("Pending review", { exact: true })).toBeVisible();
  await expect(page.locator("#stream-status")).toContainText("interrupted");
  const active = await context.newPage();
  await connect(active, service);
  await active.getByRole("button", { name: "Approve", exact: true }).click();
  await expect(active.locator("#run-status")).toHaveText("completed");
  const conflict = page.waitForResponse(
    (res) => res.url().endsWith("/response") && res.status() === 409,
  );
  await page.getByRole("button", { name: "Approve", exact: true }).click();
  await conflict;
  await expect(page.getByRole("status")).toContainText(
    "Review already changed",
  );
  expect(JSON.parse(await service.command("audit")).mutations).toBe(1);
  await service.command("window");
  await page.unroute("**/events?*");
  const expired = page.waitForResponse(
    (res) => res.url().includes("/events?") && res.status() === 410,
  );
  await page.getByRole("button", { name: "Reconnect" }).click();
  await expired;
  await expect(page.locator("#events")).toContainText(
    "History resumed at snapshot",
  );
  await expect(page.locator("#run-status")).toHaveText("completed");
  await expect(page.locator("#lag")).toHaveText("0 events");
  await service.command("expire");
  await expect(page.getByRole("status")).toContainText("Session expired", {
    timeout: 22_000,
  });
  await expect(page.getByLabel("Run ID")).toBeEmpty();
  expect(new URL(page.url()).searchParams.has("run")).toBe(false);
  await expect(page.locator("#workspace")).toBeEmpty();
  await expect(page.getByText("A-104", { exact: false })).toHaveCount(0);
  expect(
    await page.evaluate(() => [localStorage.length, sessionStorage.length]),
  ).toEqual([0, 0]);
  await connect(page, service, "b");
  await expect(page.getByRole("status")).toHaveText("Record not found.");
  await expect(page.locator("#workspace")).toBeEmpty();
});

test("start a fresh thread from Studio and reject the proposed change", async ({
  page,
  service,
}) => {
  await page.goto(service.base + "/studio");
  await page.getByLabel("Access token").fill("a");
  await page.getByRole("button", { name: "Connect", exact: true }).click();
  await page.getByRole("button", { name: "Start new run" }).click();
  await expect(page.getByText("Pending review", { exact: true })).toBeVisible();
  await expect(page.locator("#run-id")).not.toHaveText(service.run);
  await page.getByRole("button", { name: "Reject", exact: true }).click();
  await expect(page.locator("#review")).toBeHidden();
  await expect(page.locator("#run-status")).toHaveText("completed");
  expect(JSON.parse(await service.command("audit")).mutations).toBe(0);
});
