import { describe, expect, test } from "nsh/test";
import type { App } from "nsh/test";
import type { Part, Problem, Row } from "evomix-native";
import { openSession, problem, session } from "../open-screens";
import {
  answer,
  calls,
  DISK_FULL,
  end,
  failure,
  message,
  part,
  tool,
  toolText as textOf,
} from "../rows-for-tests";

const LIST = "id:conversation";
const COMPOSER = "label:Message Codex";
const SEND_AGAIN = "role:button[Send Again]";
const TRY_AGAIN = "role:button[Try Again]";
const NOT_READ = "EvoMix cannot read this part of the session.";
const NOT_SAVED = "EvoMix could not save what the agent did, so it stopped the agent.";
const UNSAVED = problem("unsaved", null, "disk is full");

const shows = (app: App, text: string) => app.texts().includes(text);
const isUnderWay = (app: App) => app.accessibility(SEND_AGAIN)?.busy;

/** Takes down what VoiceOver would say. */
const listening = (said: string[]) => ({
  modules: { nsh: { announce: (text: string) => said.push(text) } },
});

describe("what cannot be read", () => {
  test("is a problem also when a call of the host fails", async () => {
    let asked = 0;
    const fails = () => Promise.reject(new Error("a mistake"));
    const earlier = () => (asked++ === 0 ? fails() : part([message(1, "Go")]));
    const { app } = await openSession({ earlier });

    await app.waitUntil(() => shows(app, NOT_READ));
    expect(shows(app, "Error: a mistake")).toBe(true);
    await app.press(TRY_AGAIN);

    expect(shows(app, "Go")).toBe(true);
  });

  test("is read again when somebody sends a message", async () => {
    const parts = [
      part([], { more: true, problem: DISK_FULL }),
      part([message(1, "Go"), message(2, "Once more")]),
    ];
    const { app, report } = await openSession({ earlier: () => parts.shift()! });

    await app.type(COMPOSER, "Once more");
    await app.press("role:button[Send]");
    await app.waitUntil(() => shows(app, "Once more"));
    expect(shows(app, NOT_READ)).toBe(false);
    await report("s1", { rows: [answer(3, "Done")] });

    expect(shows(app, "Done")).toBe(true);
  });

  test("is read again for a message that was sent meanwhile", async () => {
    let fail = () => {};
    const first = new Promise<Part>((resolve) => {
      fail = () => resolve(part([], { more: true, problem: DISK_FULL }));
    });
    const parts = [first, part([message(1, "Go"), message(2, "Once more")])];
    const { app } = await openSession({ earlier: () => parts.shift()! });

    await app.type(COMPOSER, "Once more");
    await app.press("role:button[Send]");
    fail();

    await app.waitUntil(() => shows(app, "Once more"));
    expect(shows(app, NOT_READ)).toBe(false);
  });

  test("does not hide the rest, which goes on", async () => {
    const rest = part([answer(5, "The end")], { more: true, problem: DISK_FULL });
    const { app, report } = await openSession(rest);

    expect(shows(app, NOT_READ)).toBe(true);
    await report("s1", { text: " is near" });

    expect(shows(app, "The end is near")).toBe(true);
  });

  test("is read aloud each time that somebody tries", async () => {
    const said: string[] = [];
    const failed = () => part([], { more: true, problem: { ...DISK_FULL } });
    const parts = [part(calls(60, 201), { more: true }), failed(), failed()];
    const { app } = await openSession({ earlier: () => parts.shift()! }, listening(said));

    expect(said).toEqual([]);
    await app.scroll(LIST, -10_000);
    expect(said).toEqual([NOT_READ]);
    await app.press(TRY_AGAIN);

    expect(said).toEqual([NOT_READ, NOT_READ]);
  });

  test("is not read aloud again when it comes back into view", async () => {
    const said: string[] = [];
    const toolText = ({ event }: { event: number }) =>
      event === 1 ? textOf("npm test") : textOf("", { problem: DISK_FULL });
    const { app } = await openSession(part(calls(60)), { toolText, ...listening(said) });

    await app.scroll(LIST, -10_000);
    await app.press("role:button[/^shell, step 1,/]");
    await app.waitUntil(() => shows(app, NOT_READ));
    await app.scroll(LIST, 10_000);
    expect(shows(app, NOT_READ)).toBe(false);
    await app.scroll(LIST, -10_000);
    expect(shows(app, NOT_READ)).toBe(true);

    expect(said).toEqual([NOT_READ]);
  });

  test("shows at the end if it is new, and can be tried again there", async () => {
    const { app, report } = await openSession(part([message(1, "Go")]));

    await report("s1", { problem: DISK_FULL });
    expect(shows(app, NOT_READ)).toBe(true);
    expect(shows(app, "disk is full")).toBe(true);
    await app.press(TRY_AGAIN);
    expect(shows(app, NOT_READ)).toBe(false);
    await report("s1", { rows: [answer(2, "Done")] });

    expect(app.texts().filter((text) => text === "Done").length).toBe(1);
  });
});

describe("what goes wrong in a session", () => {
  test("is read aloud when it happens, and not when it is old", async () => {
    const said: string[] = [];
    const rows = [message(1, "Go"), failure(2, "Old")];
    const { report } = await openSession(part(rows), listening(said));

    await report("s1", {
      rows: [answer(3, "Nearly"), tool(4), failure(6, "No network\nTry it later"), end(7, "ended")],
    });
    await report("s1", { problem: DISK_FULL });

    expect(said).toEqual(["No network", "Codex ended unexpectedly.", NOT_READ]);
  });

  test("has a title and says more below it", async () => {
    const rows = [
      failure(1, "Codex could not sign in.\nRun \"codex login\".\n401"),
      end(2, "ended"),
      end(3, "interrupted"),
    ];
    const { app } = await openSession(part(rows));

    const texts = app.texts();
    const first = texts.indexOf("Codex could not sign in.");
    expect(texts.slice(first, first + 6)).toEqual([
      "Codex could not sign in.",
      "Run \"codex login\".\n401",
      "Codex ended unexpectedly.",
      "exit status: 3\nout of memory",
      "EvoMix was closed while Codex was working.",
      "Codex may have done a part of the work.",
    ]);
  });

  test("shows at the end when it could not be stored, until the next message", async () => {
    const said: string[] = [];
    const { app, report } = await openSession(part([message(1, "Go")]), listening(said));

    await report("s1", { problem: UNSAVED });
    expect(said).toEqual([NOT_SAVED]);
    expect(shows(app, NOT_SAVED)).toBe(true);
    expect(shows(app, "disk is full")).toBe(true);
    expect(app.count(TRY_AGAIN)).toBe(0);
    await app.type(COMPOSER, "Again");
    await app.press("role:button[Send]");
    expect(shows(app, NOT_SAVED)).toBe(false);
    await report("s1", { rows: [message(5, "Again")] });

    expect(shows(app, "Again")).toBe(true);
  });

  test("still shows there after somebody has read the beginning", async () => {
    const parts = [part(calls(60, 201), { more: true }), part([message(1, "Go")])];
    const { app, report } = await openSession({ earlier: () => parts.shift()! });

    await report("s1", { problem: UNSAVED });
    await app.scroll(LIST, -10_000);
    expect(shows(app, "Go")).toBe(true);
    await app.scroll(LIST, 10_000);

    expect(shows(app, NOT_SAVED)).toBe(true);
  });

  const cases: [string, Row[], boolean][] = [
    ["nothing", [message(1, "Go"), failure(2, "x")], true],
    ["an end", [message(1, "Go"), end(2, "ended")], true],
    ["two problems", [message(1, "Go"), failure(2, "x"), end(3, "interrupted")], true],
    ["an answer", [message(1, "Go"), answer(2, "Yes"), failure(3, "x")], false],
    ["a tool call", [message(1, "Go"), tool(2), failure(4, "x")], false],
    ["Stop", [message(1, "Go"), end(2, "stopped")], false],
  ];
  for (const [what, rows, isThere] of cases) {
    test(`${isThere ? "offers" : "does not offer"} to send again after ${what}`, async () => {
      const { app } = await openSession(part(rows));

      expect(app.count(SEND_AGAIN)).toBe(isThere ? 1 : 0);
    });
  }

  test("cannot be answered while the agent is on its way out", async () => {
    let finish = () => {};
    const stop = () => new Promise<void>((resolve) => (finish = resolve));
    const { app, tell } = await openSession(part([message(1, "Go"), failure(2, "x")]), {
      sessions: [session({ state: "working", running: true })],
      answers: { "Host.stop": stop },
    });

    await app.press("role:button[Stop]");
    // The list can know it before the host answers.
    await tell([session({ state: "stopped" })]);
    expect(app.count(SEND_AGAIN)).toBe(0);
    finish();

    await app.waitUntil(() => app.count(SEND_AGAIN) === 1);
  });

  test("tells when the agent cannot be stopped", async () => {
    const { app } = await openSession(part([message(1, "Go")]), {
      sessions: [session({ state: "working", running: true })],
      answers: { "Host.stop": () => Promise.reject(new Error("a mistake")) },
    });
    const asked: string[] = [];
    app.onDialog(({ title, message }) => {
      asked.push(`${title} ${message}`);
      return "OK";
    });

    await app.press("role:button[Stop]");
    expect(asked).toEqual(["EvoMix could not stop the agent. Error: a mistake"]);
    await app.press("role:button[Stop]");

    expect(asked.length).toBe(2);
  });

  test("can be answered once the host has answered for the message before", async () => {
    const answers: ((refusal: null) => void)[] = [];
    const send = () => new Promise<null>((resolve) => answers.push(resolve));
    const { app, report } = await openSession(part([answer(1, "Hello")]), {
      answers: { "Host.send": send },
    });

    await app.type(COMPOSER, "Go");
    await app.press("role:button[Send]");
    // An agent that fails at once can be faster than that answer.
    await report("s1", { rows: [message(2, "Go"), failure(3, "x")] });
    expect(isUnderWay(app)).toBe(true);
    answers[0]!(null);
    await app.waitUntil(() => isUnderWay(app) === false);
    await app.press(SEND_AGAIN);

    expect(answers.length).toBe(2);
  });

  /** Goes to Send Again with the keyboard. The host answers each text with `refusal`. */
  async function reachSendAgain(refusal: Problem | null = null) {
    const sent: string[] = [];
    const send = async (_session: string, _message: string, text: string) => {
      sent.push(text);
      return refusal;
    };
    const screens = await openSession(part([message(1, "Go"), failure(2, "x")]), {
      sessions: [session({ state: "failed", running: true })],
      answers: { "Host.send": send },
    });
    // After the list of sessions come Server, More and Send Again.
    for (let stop = 0; stop < 3; stop++) await screens.app.keyboard.press("tab");
    return { ...screens, sent };
  }

  test("keeps the focus on Send Again when the session is reported again", async () => {
    const { app, tell, sent } = await reachSendAgain();

    await tell([session({ state: "failed" })]);
    await app.keyboard.press("enter");

    expect(sent).toEqual(["Go"]);
  });

  test("keeps the focus on Send Again after a refusal", async () => {
    const { app, sent } = await reachSendAgain(DISK_FULL);

    await app.keyboard.press("enter");
    await app.waitUntil(() => shows(app, "disk is full"));
    await app.keyboard.press("enter");

    expect(sent).toEqual(["Go", "Go"]);
  });

  test("keeps the focus on Send Again after a no to the folder", async () => {
    const { app, sent } = await reachSendAgain(problem("notTrusted", "/code/web-shop"));

    await app.keyboard.press("enter");
    await app.waitFor("role:dialog");
    await app.keyboard.press("escape");
    await app.waitFor("role:dialog", { state: "gone" });
    await app.keyboard.press("enter");

    expect(sent).toEqual(["Go", "Go"]);
  });

  test("is answered with one message at a time", async () => {
    const sent: string[][] = [];
    const answers: (() => void)[] = [];
    const send = (...message: string[]) => {
      sent.push(message);
      return new Promise<void>((resolve) => answers.push(resolve));
    };
    const { app } = await openSession(part([message(1, "Go"), failure(2, "x")]), {
      answers: { "Host.send": send },
    });

    await app.press(SEND_AGAIN);
    expect(isUnderWay(app)).toBe(true);
    await app.press(SEND_AGAIN);

    expect(answers.length).toBe(1);
    expect(sent.map(([, , text]) => text)).toEqual(["Go"]);
  });

  test("can be answered by sending the last message once more", async () => {
    const sent: string[][] = [];
    const send = async (...message: string[]) => {
      sent.push(message);
      return null;
    };
    const { app, tell } = await openSession(
      part([message(1, "First"), message(2, "Second"), failure(3, "x")]),
      { answers: { "Host.send": send } },
    );

    await app.type(COMPOSER, "Unsent");
    await app.press(SEND_AGAIN);
    expect(sent.map(([id, , text]) => [id, text])).toEqual([["s1", "Second"]]);
    expect(sent[0]![1]).not.toBe("m2");
    expect(app.value(COMPOSER)).toBe("Unsent");
    await tell([session({ state: "working" })]);

    expect(app.count(SEND_AGAIN)).toBe(0);
  });
});
