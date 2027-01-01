import { describe, expect, test } from "nsh/test";
import type { App } from "nsh/test";
import { openSession, session } from "../open-screens";
import { answer, calls, message, part, toolText } from "../rows-for-tests";

const LIST = "id:conversation";
const COMPOSER = "label:Message Codex";
const LAST = "text:The last answer.";
const ROWS = [
  ...Array.from({ length: 60 }, (_, index) => message(index + 1, `Message ${index + 1}`)),
  answer(61, "The last answer."),
];

const bottom = (app: App, target: string) => {
  const { y, height } = app.layout(target)!;
  return y + height;
};
/** How far this is above the lower edge of the conversation. Below zero, it is out of view. */
const room = (app: App, target: string) => bottom(app, LIST) - bottom(app, target);

async function goUpAndBack(app: App) {
  const before = room(app, LAST);
  await app.keyboard.press("pageup");
  await app.waitUntil(() => room(app, LAST) < before);
  await app.keyboard.press("pagedown");
  await app.waitUntil(() => room(app, LAST) === before);
}

describe("Page Up and Page Down", () => {
  test("move a conversation of messages while somebody writes", async () => {
    const { app } = await openSession(part(ROWS));
    const { height } = app.layout(LIST)!;
    await app.type(COMPOSER, "Go on");
    const before = room(app, LAST);

    await app.keyboard.press("pageup");
    await app.waitUntil(() => room(app, LAST) < before);

    const moved = before - room(app, LAST);
    // A part of what was in view stays there, so that nobody misses a line.
    expect(moved).toBeGreaterThan(height / 2);
    expect(moved).toBeLessThan(height);
    await app.keyboard.press("pagedown");
    await app.waitUntil(() => room(app, LAST) === before);
    expect(app.value(COMPOSER)).toBe("Go on");
  });

  test("lead back to an end that stays in view while the message box grows", async () => {
    const { app, report } = await openSession(part(ROWS));
    await app.type(COMPOSER, "Go on");
    const before = room(app, LAST);
    await goUpAndBack(app);

    await app.type(COMPOSER, "One\ntwo\nthree\nfour\nfive\nsix");

    expect(room(app, LAST)).toBe(before);
    await report("s1", { rows: [message(62, "Message 62")] });
    expect(room(app, "text:Message 62")).toBeGreaterThan(0);
  });

  test("lead back to an end that stays in view while an answer grows", async () => {
    const sessions = [session({ state: "working", running: true })];
    const { app, report } = await openSession(part(ROWS), { sessions });
    await app.type(COMPOSER, "Go on");
    const before = room(app, LAST);
    await goUpAndBack(app);

    await report("s1", { text: "\n\nIt goes on." });

    expect(room(app, "text:It goes on.")).toBe(before);
  });

  test("leave a tool where it is when somebody opens it", async () => {
    const { app } = await openSession(part(calls(60)), { toolText: () => toolText("What it did") });
    const lines = calls(60).map(({ text }) => `role:button[shell, ${text}, Done]`);
    const isInView = (line: string) => (app.layout(line)?.y ?? 0) > app.layout(LIST)!.y;
    await app.type(COMPOSER, "Go on");
    const before = lines.findIndex(isInView);
    await app.keyboard.press("pageup");
    await app.waitUntil(() => lines.findIndex(isInView) < before);

    const first = lines.find(isInView)!;
    const { y } = app.layout(first)!;
    await app.press(first);
    await app.waitUntil(() => app.shows("text:/What it did/"));

    expect(app.layout(first)!.y).toBe(y);
  });
});
