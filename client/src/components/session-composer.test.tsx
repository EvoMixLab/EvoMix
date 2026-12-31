import { describe, expect, test } from "nsh/test";
import type { App } from "nsh/test";
import type { Problem } from "evomix-native";
import { openScreens, openSession, problem, session } from "../open-screens";
import type { ScreenOptions } from "../open-screens";
import { DISK_FULL, message, part } from "../rows-for-tests";

const COMPOSER = "label:Message Codex";
const SEND = "role:button[Send]";
const STOP = "role:button[Stop]";
const MORE = "role:button[More]";
const STOP_AGENT = "role:menuitem[Stop Agent]";

const working = session({ state: "working", running: true });
const stopped = session({ state: "stopped" });

/** Opens a session with one message. */
const openComposer = (options: ScreenOptions = {}) =>
  openSession(part([message(1, "Go")]), options);

/** A function of the host that answers when the test says so. */
function slowly<Answer>() {
  const asked: string[][] = [];
  const answers: ((answer: Answer) => void)[] = [];
  const ask = (...given: string[]) => {
    asked.push(given);
    return new Promise<Answer>((resolve) => answers.push(resolve));
  };
  return { ask, asked, answer: (answer: Answer) => answers.shift()!(answer) };
}

const isOff = (app: App, button: string) => app.accessibility(button)?.disabled;

describe("the composer of a session", () => {
  test("sends a message at a time", async () => {
    const host = slowly<Problem | null>();
    const { app } = await openComposer({ answers: { "Host.send": host.ask } });

    expect(isOff(app, SEND)).toBe(true);
    await app.type(COMPOSER, "Also this");
    await app.press(SEND);
    expect(app.value(COMPOSER)).toBe("");
    await app.type(COMPOSER, "And that");
    expect(isOff(app, SEND)).toBe(true);
    host.answer(null);
    await app.waitUntil(() => !isOff(app, SEND));
    await app.press(SEND);

    expect(host.asked.map(([id, , text]) => [id, text])).toEqual([
      ["s1", "Also this"],
      ["s1", "And that"],
    ]);
    expect(host.asked[0]![1]).not.toBe(host.asked[1]![1]);
  });

  test("gets a refused message back", async () => {
    const { app } = await openComposer({ answers: { "Host.send": DISK_FULL } });

    await app.type(COMPOSER, "Also this");
    await app.press(SEND);

    expect(app.value(COMPOSER)).toBe("Also this");
    expect(app.texts()).toContain(
      "EvoMix could not save your message, so the agent did not get it.",
    );
  });

  test("asks again if its folder leads elsewhere now", async () => {
    const problems: (Problem | null)[] = [
      problem("notTrusted", "/private/code/other"),
      null,
    ];
    const sent: string[][] = [];
    const trusted: string[] = [];
    const { app } = await openComposer({
      answers: {
        "Host.send": async (...given: string[]) => {
          sent.push(given);
          return problems.shift()!;
        },
        "Host.trust": async (folder: string) => {
          trusted.push(folder);
          return null;
        },
      },
    });

    await app.type(COMPOSER, "Also this");
    await app.press(SEND);
    expect(app.count('role:dialog[Do you trust the files in "other"?]')).toBe(1);
    await app.press("role:button[Trust and Start]");

    expect(trusted).toEqual(["/private/code/other"]);
    expect(sent.length).toBe(2);
    expect(sent[1]).toEqual(sent[0]!);
  });

  test("keeps unsent text for each session", async () => {
    const other = session({ id: "s2", title: "Write a page" });
    const { app } = await openComposer({ sessions: [session(), other] });

    await app.type(COMPOSER, "For the first");
    await app.press("role:treeitem[/^Write a page/]");
    expect(app.value(COMPOSER)).toBe("");
    expect(JSON.parse(app.storage()["draft.s1"]!).text).toBe("For the first");
    await app.press("role:treeitem[/^Fix the login/]");

    expect(app.value(COMPOSER)).toBe("For the first");
  });

  describe("whose text was on its way when EvoMix ended", () => {
    const stored = (name: string, text = "") => ({
      "draft.s1": JSON.stringify({ text, message: "m9", sent: { text: "Go", message: name } }),
    });

    test("forgets it if the host has it", async () => {
      const { app } = await openComposer({ storage: stored("m1") });

      expect(app.value(COMPOSER)).toBe("");
      expect(app.storage()["draft.s1"]).toBeUndefined();
    });

    test("gets it back if the host does not have it", async () => {
      const { app } = await openComposer({ storage: stored("m7", "Faster") });

      expect(app.value(COMPOSER)).toBe("Go\nFaster");
      expect(["m7", "m9"]).not.toContain(JSON.parse(app.storage()["draft.s1"]!).message);
    });

    test("waits until the end of the session has been read", async () => {
      const parts = [part([], { more: true, problem: DISK_FULL }), part([message(1, "Go")])];
      const { app } = await openComposer({
        storage: stored("m1"),
        earlier: () => parts.shift()!,
      });

      expect(app.texts()).toContain("disk is full");
      expect(app.count(COMPOSER)).toBe(0);
      await app.press("role:button[Try Again]");

      expect(app.value(COMPOSER)).toBe("");
    });
  });

  test("has the keyboard focus when its session has just begun", async () => {
    const setup = { session: "n1", folder: "/code/web-shop", agent: "codex", model: null };
    const { app, tell } = await openScreens({
      sessions: [session()],
      storage: { "draft.new": JSON.stringify({ text: "Go", message: "m1", setup }) },
    });

    await app.press(SEND);
    await tell([session({ id: "n1", title: "Go", state: "working" })]);
    await app.keyboard.press("x");
    expect(app.value(COMPOSER)).toBe("x");
    // Whoever looks through the sessions goes on with the arrow keys.
    await app.press("role:treeitem[/^Fix the login/]");
    await app.keyboard.press("y");

    expect(app.value(COMPOSER)).toBe("");
  });
});

describe("an agent at work", () => {
  test("has a sign and a button to stop it", async () => {
    const { app, tell } = await openComposer({ sessions: [working] });

    expect(app.texts()).toContain("Working…");
    expect(app.count(STOP)).toBe(1);
    await tell([session({ state: "needsAnswer", running: true })]);
    expect(app.texts()).not.toContain("Working…");
    expect(app.count(STOP)).toBe(1);
    await tell([session({ running: true })]);

    expect(app.count(STOP)).toBe(0);
  });

  test("gets nothing while it stops", async () => {
    const host = slowly<undefined>();
    const { app, tell } = await openComposer({
      sessions: [working],
      answers: { "Host.stop": host.ask },
    });

    await app.type(COMPOSER, "And that");
    await app.press(STOP);
    expect(app.accessibility(STOP)?.busy).toBe(true);
    expect(isOff(app, SEND)).toBe(true);
    // The list can know it before the host answers.
    await tell([stopped]);
    expect(app.accessibility(STOP)?.busy).toBe(true);
    await app.press(STOP);
    expect(host.asked).toEqual([["s1"]]);
    host.answer(undefined);
    await app.waitUntil(() => app.count(STOP) === 0);

    expect(isOff(app, SEND)).toBe(false);
  });

  test("can be stopped from the menu, too, also between two turns", async () => {
    const host = slowly<undefined>();
    const { app, tell } = await openComposer({ answers: { "Host.stop": host.ask } });
    const canStop = async () => {
      await app.press(MORE);
      const answer = !isOff(app, STOP_AGENT);
      await app.keyboard.press("escape");
      return answer;
    };

    expect(await canStop()).toBe(false);
    await tell([session({ running: true })]);
    expect(await canStop()).toBe(true);
    await tell([session({ state: "working" })]);
    await app.press(MORE);
    await app.press(STOP_AGENT);
    expect(host.asked).toEqual([["s1"]]);

    expect(await canStop()).toBe(false);
  });
});
