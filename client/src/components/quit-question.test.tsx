import { describe, expect, test } from "nsh/test";
import type { App } from "nsh/test";
import { openScreens, openWith, problem, session } from "../open-screens";
import { calm } from "../requests-for-tests";

const CANCEL = "role:button[Cancel]";
const STOP = "role:button[Stop and Quit]";

/** So many sessions with an agent at work, and one that has finished. */
const busy = (count: number) => {
  const working = (_: unknown, index: number) => session({ id: `s${index + 1}`, state: "working" });
  return [session({ id: "s0" }), ...Array.from({ length: count }, working)];
};

/** Presses the dark area around the question. Only what it covers knows its name. */
async function pressBeside(app: App) {
  const press = app.press("role:button[Server]");
  const covered = await press.then(() => "", String);
  const [, backdrop] = /reaches `(view:\d+)`/.exec(covered)!;
  await app.press(backdrop!, { position: { x: 5, y: 5 } });
}

describe("quitting", () => {
  const cases: [number, string, string][] = [
    [
      1,
      "An agent is still working",
      "If you quit EvoMix, it stops. You can go on with its session later.",
    ],
    [
      2,
      "Two agents are still working",
      "If you quit EvoMix, they stop. You can go on with their sessions later.",
    ],
    [
      3,
      "3 agents are still working",
      "If you quit EvoMix, they stop. You can go on with their sessions later.",
    ],
  ];
  for (const [count, title, text] of cases) {
    test(`asks with ${count} at work`, async () => {
      const { app } = await openScreens({ sessions: busy(count) });

      await app.quitRequest();

      expect(app.count(`role:dialog[${title}]`)).toBe(1);
      expect(app.texts()).toContain(text);
      expect(app.quit()).toBe(false);
    });
  }

  test("asks once, also when the Mac shuts down meanwhile", async () => {
    const { app, tell } = await openScreens({ sessions: busy(2) });

    await app.quitRequest();
    await tell([session({ id: "s1" })]);
    await app.quitRequest();

    expect(app.count("role:dialog[Two agents are still working]")).toBe(1);
  });

  test("asks also while an agent waits for an answer", async () => {
    const { app } = await openScreens({ sessions: [session({ state: "needsAnswer" })] });

    await app.quitRequest();

    expect(app.count("role:dialog[An agent is still working]")).toBe(1);
  });

  test("Return says no", async () => {
    const { app } = await openScreens({ sessions: busy(1) });

    await app.quitRequest();
    expect(app.count(STOP)).toBe(1);
    await app.keyboard.press("enter");

    await app.waitUntil(() => app.count(STOP) === 0);
    expect(app.quit()).toBe(false);
  });

  test("a second Return does not start what waits in the composer", async () => {
    let starts = 0;
    const start = () => {
      starts++;
      return null;
    };
    const options = { sessions: busy(1), answers: { "Host.start": start } };
    const { app } = await openWith("Fix it", options);
    await app.keyboard.press("s");
    expect(app.value("label:What should the agent do?")).toBe("Fix its");

    await app.quitRequest();
    await app.keyboard.press("enter");
    await app.waitUntil(() => app.count(STOP) === 0);
    await app.keyboard.press("enter");
    expect(starts).toBe(0);
    await calm(app);
    await app.keyboard.press("enter");

    await app.waitUntil(() => starts > 0);
  });

  test("goes on after No, and asks the next time again", async () => {
    let closings = 0;
    const close = async () => void (closings += 1);
    const { app } = await openScreens({ sessions: busy(1), answers: { "Host.close": close } });

    await app.quitRequest();
    await app.press(CANCEL);
    await app.waitUntil(() => app.count(CANCEL) === 0);
    expect(closings).toBe(0);
    await app.quitRequest();

    expect(app.count(CANCEL)).toBe(1);
    expect(app.quit()).toBe(false);
  });

  test("waits for the agents, and stores what was typed", async () => {
    let finish = () => {};
    const close = () => new Promise<void>((resolve) => (finish = resolve));
    const { app } = await openScreens({ sessions: busy(1), answers: { "Host.close": close } });
    await app.press("role:treeitem[/^Fix the login, Working/]");
    await app.type("label:Message Codex", "Half a thought");

    await app.quitRequest();
    await app.press(STOP);
    expect(app.accessibility("role:button[Stopping…]")?.busy).toBe(true);
    expect(app.accessibility(CANCEL)?.disabled).toBe(true);
    await app.keyboard.press("escape");
    await pressBeside(app);
    expect(app.count(CANCEL)).toBe(1);
    expect(JSON.parse(app.storage()["draft.s1"]!).text).toBe("Half a thought");
    expect(app.quit()).toBe(false);
    finish();

    await app.waitUntil(() => app.quit());
  });

  test("changes nothing when it is asked for again meanwhile", async () => {
    const closings: (() => void)[] = [];
    const close = () => new Promise<void>((resolve) => closings.push(resolve));
    const { app } = await openScreens({ sessions: busy(1), answers: { "Host.close": close } });

    await app.quitRequest();
    await app.press(STOP);
    await app.quitRequest();

    expect(app.accessibility("role:button[Stopping…]")?.busy).toBe(true);
    expect(closings.length).toBe(1);
  });

  test("waits for a text that is on its way to the disk", async () => {
    let finish = () => {};
    const setItem = () => new Promise<void>((resolve) => (finish = resolve));
    const modules = { nsh: { "Storage.setItem": setItem } };
    const { app } = await openScreens({ sessions: [session()], modules });
    await app.press("role:treeitem[/^Fix the login/]");
    await app.type("label:Message Codex", "Half a thought");
    // This leaves the conversation, which stores the text.
    await app.press("role:button[Server]");

    await app.quitRequest();
    expect(app.quit()).toBe(false);
    finish();

    await app.waitUntil(() => app.quit());
  });

  describe("without room for a text", () => {
    const QUESTION = "role:dialog[EvoMix cannot keep your unsent text]";

    /** The storage takes a text only when `tries` have failed. */
    async function openFull(tries: number, sessions = [session()]) {
      let closings = 0;
      const setItem = () => (tries-- > 0 ? Promise.reject(new Error("full")) : undefined);
      const screens = await openScreens({
        sessions,
        answers: { "Host.close": async () => void (closings += 1) },
        modules: { nsh: { "Storage.setItem": setItem } },
      });
      await screens.app.press("role:treeitem[/^Fix the login/]");
      await screens.app.type("label:Message Codex", "Half a thought");
      return { ...screens, closings: () => closings };
    }

    test("asks before the text is lost, also when no agent is at work", async () => {
      const { app, closings } = await openFull(Infinity);

      await app.quitRequest();
      await app.waitUntil(() => app.count(QUESTION) === 1);
      expect(app.texts()).toContain("The space for it is full. If you quit EvoMix, it is lost.");
      await app.press(CANCEL);
      await app.waitUntil(() => app.count(CANCEL) === 0);
      expect(app.value("label:Message Codex")).toBe("Half a thought");
      expect(closings()).toBe(0);
      await app.quitRequest();
      await app.waitUntil(() => app.count(QUESTION) === 1);
      expect(app.quit()).toBe(false);
      await app.press("role:button[Quit Anyway]");

      await app.waitUntil(() => app.quit());
      expect(closings()).toBe(1);
    });

    test("asks after the question about the agents, and before they stop", async () => {
      const { app, closings } = await openFull(Infinity, [session({ state: "working" })]);

      await app.quitRequest();
      await app.press(STOP);
      await app.waitUntil(() => app.count(QUESTION) === 1);

      expect(closings()).toBe(0);
    });

    test("tries it once more", async () => {
      const { app } = await openFull(1);
      await app.clock!.runFor(400);
      expect(app.texts()).toContain("EvoMix cannot keep this text until you send it.");

      await app.quitRequest();

      await app.waitUntil(() => app.quit());
    });
  });

  const failures: [string, () => Promise<unknown>, string][] = [
    ["cannot close", async () => problem("database", null, "a mistake"), "a mistake"],
    ["does not answer", () => Promise.reject(new Error("a mistake")), "Error: a mistake"],
  ];
  for (const [what, close, reason] of failures) {
    test(`says that the host ${what}, and only then quits`, async () => {
      const { app } = await openScreens({ sessions: busy(1), answers: { "Host.close": close } });

      await app.quitRequest();
      await app.press(STOP);
      const question = "role:dialog[EvoMix could not close your sessions]";
      await app.waitUntil(() => app.count(question) === 1);
      expect(app.texts()).toContain(reason);
      // Nothing works any more, so nobody can go back.
      expect(app.count(CANCEL)).toBe(0);
      await app.keyboard.press("escape");
      expect(app.count(question)).toBe(1);
      expect(app.quit()).toBe(false);
      await app.press("role:button[Quit]");

      await app.waitUntil(() => app.quit());
    });
  }

  test("a logout waits for the answer, and No stops it", async () => {
    let options: unknown;
    let cancels = 0;
    const desktop = {
      "Application.setQuitRequestOptions": (given: unknown) => void (options = given),
      "Application.cancelQuitRequest": () => void (cancels += 1),
    };
    const modules = { "nsh/desktop": desktop };
    const { app } = await openScreens({ sessions: busy(1), modules });
    expect(options).toEqual({ system: true });

    await app.quitRequest();
    expect(cancels).toBe(0);
    await app.press(CANCEL);

    expect(cancels).toBe(1);
  });

  test("closes the window without a question when no agent is at work", async () => {
    const closings: (() => void)[] = [];
    const close = () => new Promise<void>((resolve) => closings.push(resolve));
    const waiting = [session({ running: true })];
    const { app } = await openScreens({ sessions: waiting, answers: { "Host.close": close } });

    await app.quitRequest();
    expect(app.windowIds()).toEqual([]);
    expect(app.quit()).toBe(false);
    // What somebody writes now could be lost, so the window stays closed.
    await app.keyboard.press("mod+n");
    await app.quitRequest();
    expect(app.windowIds()).toEqual([]);
    expect(closings.length).toBe(1);
    closings[0]!();

    await app.waitUntil(() => app.quit());
  });

  test("opens the window again if there is a question after all", async () => {
    const close = async () => problem("database", null, "a mistake");
    const { app } = await openScreens({ sessions: [session()], answers: { "Host.close": close } });

    await app.quitRequest();

    await app.waitUntil(() => app.count("role:dialog[EvoMix could not close your sessions]") === 1);
  });
});
