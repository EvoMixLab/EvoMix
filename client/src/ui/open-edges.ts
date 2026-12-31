import { expect, open } from "nsh/test";
import type { App, OpenOptions } from "nsh/test";

const WINDOW: OpenOptions = { platform: "macos", width: 900, height: 1000 };

/** The edge cases of the controls, in a window that shows them all. */
export function openEdges(options: OpenOptions = {}) {
  return open("./edges.fixture.tsx", { ...WINDOW, ...options });
}

/** Long texts in a narrow column. */
export function openNarrow() {
  return open("./narrow.fixture.tsx", WINDOW);
}

/** Attachments with unusual names, and one that changes. */
export function openAttachments() {
  return open("./attachments.fixture.tsx", { ...WINDOW, height: 1400 });
}

/** Controls that change under the focus. */
export function openLive() {
  return open("./live.fixture.tsx", WINDOW);
}

/** One line of a text that begins from right to left. */
export function openDirection() {
  return open("./direction.fixture.tsx", { platform: "macos", width: 400, height: 200 });
}

/** What the window looks like, or undefined in a headless run, which draws nothing. */
export async function picture(app: App) {
  const drawn = await app.screenshot().catch((error: unknown) => {
    expect(String(error)).toContain("needs a real platform");
  });
  expect(drawn?.length).not.toBe(0);
  return drawn && String(drawn);
}

/** Wait for Stop to leave, optionally waiting for the composer to take focus. */
export async function waitForStopToFinish(app: App, testID: string, expectFocus = true) {
  const box = `id:${testID} >> id:composer-box`;
  const resting = JSON.stringify(app.viewStyle(box)?.borderColors);
  await app.waitFor(`id:${testID} >> role:button[Stop]`, { state: "gone" });
  if (expectFocus) {
    await app.waitUntil(() => JSON.stringify(app.viewStyle(box)?.borderColors) !== resting);
  }
}

export async function finishWhileStopFocused(app: App, testID: string) {
  await app.keyboard.press("tab");
  await waitForStopToFinish(app, testID);
}
