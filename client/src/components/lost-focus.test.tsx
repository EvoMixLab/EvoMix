import { describe, expect, test } from "nsh/test";
import type { App } from "nsh/test";
import { openSession, problem, session } from "../open-screens";
import { isInComposer, stepBack } from "../requests-for-tests";
import { answer, failure, message, part } from "../rows-for-tests";

const FULL = problem("database", null, "disk is full");
const ONE_WORKS = "role:dialog[An agent is still working]";

async function pressTab(app: App, times: number) {
  for (let stop = 0; stop < times; stop++) await app.keyboard.press("tab");
}

describe("the composer gets the focus of a button that goes away", () => {
  test("after Go to the End", async () => {
    const rows = Array.from({ length: 60 }, (_, index) => answer(index + 1, `Step ${index}`));
    const { app } = await openSession(part(rows));
    await app.scroll("id:conversation", -10_000);

    // New Session stands before the list, the text field at the end, and the button before it.
    await stepBack(app, 3);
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

  test("after Send Again, once the question is gone behind which it has gone", async () => {
    const other = session({ id: "s2", title: "Other", state: "working", running: true });
    const { app, tell } = await openSession(part([message(1, "Go"), failure(2, "x")]), {
      sessions: [session({ state: "failed", running: true }), other],
    });
    await pressTab(app, 3);

    await app.quitRequest();
    await app.waitFor(ONE_WORKS);
    await tell([session({ state: "working", running: true })]);
    await app.waitFor("role:button[Send Again]", { state: "gone" });
    // Return still answers the question.
    await app.keyboard.press("enter");
    await app.waitFor(ONE_WORKS, { state: "gone" });

    expect(await isInComposer(app)).toBe(true);
  });
});
