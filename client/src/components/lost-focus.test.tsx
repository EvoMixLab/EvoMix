import { describe, expect, test } from "nsh/test";
import type { App } from "nsh/test";
import { openSession, problem, session } from "../open-screens";
import { stepBack } from "../requests-for-tests";
import { answer, failure, message, part } from "../rows-for-tests";

const COMPOSER = "label:Message Codex";
const FULL = problem("database", null, "disk is full");

/** Whether the next key goes into the text field of the composer. */
async function isInComposer(app: App) {
  await app.keyboard.press("x");
  return app.value(COMPOSER) === "x";
}

async function pressTab(app: App, times: number) {
  for (let stop = 0; stop < times; stop++) await app.keyboard.press("tab");
}

describe("the composer gets the focus of a button that goes away", () => {
  test("after Go to the End", async () => {
    const rows = Array.from({ length: 60 }, (_, index) => answer(index + 1, `Step ${index}`));
    const { app } = await openSession(part(rows));
    await app.scroll("id:conversation", -10_000);

    // New Session stands before the list, the paperclip at the end, the text field before it, and
    // the button before that.
    await stepBack(app, 4);
    await app.keyboard.press("enter");

    await app.waitFor("role:button[Go to the End]", { state: "gone" });
    expect(await isInComposer(app)).toBe(true);
  });

  test("after Try Again", async () => {
    const parts = [part([], { more: true, problem: FULL }), part([message(1, "Go")])];
    const { app } = await openSession({ earlier: () => parts.shift()! });
    await app.waitFor("role:button[Try Again]");

    // After the list of sessions come Server, More and Try Again.
    await pressTab(app, 3);
    await app.keyboard.press("enter");

    await app.waitFor("role:button[Try Again]", { state: "gone" });
    expect(await isInComposer(app)).toBe(true);
  });

  test("after Send Again", async () => {
    const { app, report, tell } = await openSession(part([message(1, "Go"), failure(2, "x")]), {
      sessions: [session({ state: "failed", running: true })],
    });

    await pressTab(app, 3);
    await app.keyboard.press("enter");
    await tell([session({ state: "working", running: true })]);
    await report("s1", { rows: [message(3, "Go"), answer(4, "Done")] });

    await app.waitFor("role:button[Send Again]", { state: "gone" });
    expect(await isInComposer(app)).toBe(true);
  });
});
