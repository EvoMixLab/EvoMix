import { expect, open } from "nsh/test";
import type { App, OpenOptions } from "nsh/test";

const WINDOW: OpenOptions = { platform: "macos", width: 900, height: 1000 };

/** The edge cases of the controls, in a window that shows them all. */
export function openEdges(options: OpenOptions = {}) {
  return open("./edges.fixture.tsx", { ...WINDOW, ...options });
}

/** Tool calls with notes, closed and open. */
export function openToolNotes() {
  return open("./tool-notes.fixture.tsx", WINDOW);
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

/** A long list that is asked for two moves at once. */
export function openScroll() {
  return open("./scroll.fixture.tsx", { platform: "macos", width: 400, height: 500 });
}

/** The window as a picture: only a real window (`--target macos`) draws one, so only it can make two pictures differ. */
export async function picture(app: App): Promise<string> {
  const drawn = await app.screenshot();
  expect(drawn.length).toBeGreaterThan(0);
  return String(drawn);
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
