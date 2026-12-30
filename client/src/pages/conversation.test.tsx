import { describe, expect, test } from "nsh/test";
import type { App } from "nsh/test";
import type { Part, Row } from "evomix-native";
import { at, openScreens, session } from "../open-screens";
import type { ScreenOptions } from "../open-screens";
import { answer, DISK_FULL, end, failure, message, part, tool } from "../rows-for-tests";

const LIST = "id:conversation";
const TO_END = "role:button[Go to the End]";
const TRY_AGAIN = "role:button[Try Again]";
const WAITS = "Waiting for Codex";

type Parts = Required<Pick<ScreenOptions, "earlier">>;

/** Opens the session "Fix the login", whose identifier is "s1". It has one part or several. */
async function openSession(content: Part | Parts, options: ScreenOptions = {}) {
  const { earlier } = "earlier" in content ? content : { earlier: () => content };
  const screens = await openScreens({ sessions: [session()], earlier, ...options });
  await screens.app.press("role:treeitem[/^Fix the login/]");
  return screens;
}

/** Many tool calls, which fill several screens. */
const calls = (count: number, from = 1) =>
  Array.from({ length: count }, (_, index) => tool(from + 2 * index));

/** Gives these parts at once. A test holds back the next one, because the app is not as fast. */
function slowly(...parts: Part[]) {
  let asked = 0;
  let answer: ((part: Part) => void) | undefined;
  return {
    earlier: () => parts[asked++] ?? new Promise<Part>((resolve) => (answer = resolve)),
    asked: () => asked,
    answer: (part: Part) => answer!(part),
  };
}

const shows = (app: App, text: string) => app.texts().includes(text);

describe("the rows of a conversation", () => {
  test("say who did what, from the oldest to the newest", async () => {
    const { app } = await openSession(
      part([
        message(1, "Why does it fail?"),
        tool(2, { text: "npm test", status: "failed" }),
        answer(4, "The clock is wrong."),
        tool(5, { tool: "apply_patch", text: "clock.ts", status: "running", output: null }),
        end(6, "stopped"),
      ]),
    );

    const texts = app.texts();
    expect(texts.slice(texts.indexOf("You"))).toEqual([
      "You",
      "Why does it fail?",
      "shell",
      "npm test",
      "Failed",
      "Codex",
      "The clock is wrong.",
      "apply_patch",
      "clock.ts",
      "Running",
      "Stopped",
    ]);
  });

  test("go on with the last answer, also after a message", async () => {
    const { app, report } = await openSession(part([message(1, "Go"), answer(2, "One")]));

    await report("s1", { text: ", two" });
    await report("s1", { rows: [message(4, "Faster")] });
    await report("s1", { text: " and three.", rows: [tool(6), answer(8, "Next")] });
    await report("s1", { text: " one" });

    expect(shows(app, "One, two and three.")).toBe(true);
    expect(shows(app, "Next one")).toBe(true);
  });

  test("tell when a tool has ended", async () => {
    const running = { status: "running" as const, output: null };
    const { app, report } = await openSession(part([tool(1, running), tool(2, running)]));

    await report("s1", { tools: [{ row: 1, status: "failed", output: 3 }] });

    expect(app.count("role:button[shell, step 1, Failed]")).toBe(1);
    expect(app.count("role:button[shell, step 2, Running]")).toBe(1);
  });

  test("tell it also when the result is faster than the part with the call", async () => {
    const slow = slowly(part(calls(60, 101), { more: true }));
    const { app, report } = await openSession(slow);

    await app.scroll(LIST, -10_000);
    await report("s1", { tools: [{ row: 5, status: "done", output: 300 }] });
    slow.answer(part([tool(5, { status: "running", output: null })]));
    await app.waitUntil(() => app.count("role:button[/^shell, step 5,/]") === 1);

    expect(app.count("role:button[shell, step 5, Done]")).toBe(1);
  });

  test("take as much work for new text with 1,000 rows as with 20", async () => {
    const layouts = async (count: number) => {
      const rows = [...calls(count), answer(5_000, "It")];
      const { app, report } = await openSession(part(rows));
      await report("s1", { text: " works" });
      const before = app.workCounts().layouts;
      await report("s1", { text: " well" });
      expect(shows(app, "It works well")).toBe(true);
      return app.workCounts().layouts - before;
    };

    expect(Math.abs((await layouts(1_000)) - (await layouts(20)))).toBeLessThanOrEqual(10);
  });
});

describe("a message", () => {
  const sent = { rows: [message(3, "Also this", "waiting")] };

  test("says after a second that it waits, until the agent has taken it", async () => {
    const { app, report } = await openSession(part([message(1, "Go")]), {
      sessions: [session({ state: "working" })],
    });

    await report("s1", sent);
    await app.clock!.runFor(900);
    expect(shows(app, WAITS)).toBe(false);
    await app.clock!.runFor(200);
    expect(shows(app, WAITS)).toBe(true);
    await report("s1", { taken: 3 });

    expect(shows(app, WAITS)).toBe(false);
  });

  test("says when the agent will get it if none is at work", async () => {
    const { app } = await openSession(part([message(1, "Go", "waiting"), end(2, "stopped")]));

    // It is an old message, so nobody has to wait for this.
    expect(shows(app, "Codex gets this with your next message.")).toBe(true);
  });

  test("of a session that has just begun waits for a second, too", async () => {
    const { app } = await openSession(part([message(1, "Go", "waiting")]), {
      sessions: [session({ state: "working", lastMessage: at(30, 23, 59, 30) })],
    });

    await app.clock!.runFor(900);
    expect(shows(app, WAITS)).toBe(false);
    await app.clock!.runFor(200);
    expect(shows(app, WAITS)).toBe(true);
  });
});

describe("a message that a hook has blocked", () => {
  const BLOCKED = "Codex did not get this.";
  const rows = [
    message(1, "One", "waiting"),
    message(2, "Two", "waiting"),
    message(3, "Three", "waiting"),
    message(4, "Four", "waiting"),
  ];
  const news = { taken: 3, blocked: [{ first: 2, through: 3 }] };
  /** What stands below the first three messages, which nobody waits for any more. */
  const below = (app: App) => {
    const texts = app.texts();
    const text = (from: string, to: string) =>
      texts.slice(texts.indexOf(from) + 1, texts.indexOf(to) - 1);
    return [text("One", "Two"), text("Two", "Three"), text("Three", "Four")];
  };
  const EXPECTED = [[], [BLOCKED], [BLOCKED]];

  test("says so as soon as that is known", async () => {
    const { app, report } = await openSession(part(rows));

    await report("s1", news);

    expect(below(app)).toEqual(EXPECTED);
  });

  test("says so when it is read later", async () => {
    const marks = [null, "blocked", "blocked", "waiting"] as const;
    const read = rows.map((row, index) => ({ ...row, mark: marks[index]! }));
    const { app, report } = await openSession(part(read));

    expect(below(app)).toEqual(EXPECTED);
    await report("s1", { taken: 4 });

    expect(below(app)).toEqual(EXPECTED);
  });

  test("says so when the news are faster than its part", async () => {
    const slow = slowly(part(calls(60, 101), { more: true }));
    const { app, report } = await openSession(slow);

    await app.scroll(LIST, -10_000);
    await report("s1", news);
    slow.answer(part(rows));
    await app.waitUntil(() => shows(app, "One"));

    expect(below(app)).toEqual(EXPECTED);
  });
});

describe("the end of a conversation", () => {
  test("stays in view until somebody scrolls up, and a button leads back", async () => {
    const { app, report } = await openSession(part(calls(60)));
    const isThere = (number: number) => app.shows(`role:button[shell, step ${number}, Done]`);

    await report("s1", { rows: [tool(501)] });
    expect(isThere(501)).toBe(true);
    expect(app.count(TO_END)).toBe(0);
    await app.scroll(LIST, -1_500);
    expect(app.count(TO_END)).toBe(1);
    await report("s1", { rows: [tool(601)] });
    expect(isThere(601)).toBe(false);
    await app.press(TO_END);
    await app.waitUntil(() => isThere(601));

    expect(app.count(TO_END)).toBe(0);
  });

  test("stays in view while the message box grows", async () => {
    const { app } = await openSession(part(calls(60)));
    const bottom = (target: string) => {
      const { y, height } = app.layout(target)!;
      return y + height;
    };
    const distance = () => bottom(LIST) - bottom("role:button[shell, step 119, Done]");
    const [before, listBefore] = [distance(), bottom(LIST)];

    await app.type("label:Message Codex", "One\ntwo\nthree\nfour\nfive\nsix");

    expect(bottom(LIST)).toBeLessThanOrEqual(listBefore - 40);
    expect(distance()).toBe(before);
  });

  test("can move out of view while nobody scrolls", async () => {
    const { app, report } = await openSession(part(calls(60)));

    await app.scroll(LIST, -300);
    expect(app.count(TO_END)).toBe(0);
    await report("s1", { rows: calls(40, 501) });

    expect(app.count(TO_END)).toBe(1);
  });
});

describe("a part of a conversation", () => {
  test("is read when somebody scrolls up to it", async () => {
    const slow = slowly(part(calls(60, 201), { more: true }));
    const { app } = await openSession(slow);

    expect(slow.asked()).toBe(1);
    await app.scroll(LIST, -10_000);
    expect(slow.asked()).toBe(2);
    slow.answer(part([message(1, "Go"), ...calls(40, 2)]));
    await app.waitUntil(() => app.count("role:button[shell, step 80, Done]") === 1);
    // What somebody reads stays where it is.
    expect(app.shows("role:button[shell, step 201, Done]")).toBe(true);
    expect(app.shows("text:Go")).toBe(false);
    await app.scroll(LIST, -10_000);

    expect(app.shows("text:Go")).toBe(true);
    expect(slow.asked()).toBe(2);
  });

  test("that cannot be read can be tried again", async () => {
    const answers = [
      part(calls(60, 201), { more: true }),
      part([], { more: true, problem: DISK_FULL }),
      part([message(1, "Go")]),
    ];
    let asked = 0;
    const { app } = await openSession({ earlier: () => answers[asked++]! });

    await app.scroll(LIST, -10_000);
    expect(shows(app, "EvoMix cannot read this part of the session.")).toBe(true);
    expect(shows(app, "disk is full")).toBe(true);
    // Scrolling alone does not try it again.
    await app.scroll(LIST, 3_000);
    await app.scroll(LIST, -10_000);
    expect(asked).toBe(2);
    await app.press(TRY_AGAIN);

    expect(app.count(TRY_AGAIN)).toBe(0);
    expect(asked).toBe(3);
  });

  test("can be tried again if it is the first one", async () => {
    const answers = [part([], { more: true, problem: DISK_FULL }), part([message(1, "Go")])];
    const { app, report } = await openSession({ earlier: () => answers.shift()! });

    await app.press(TRY_AGAIN);
    expect(shows(app, "Go")).toBe(true);
    await report("s1", { rows: [answer(2, "Done")] });

    expect(shows(app, "Done")).toBe(true);
  });

  test("that takes long says so", async () => {
    const slow = slowly();
    const { app } = await openSession(slow);

    await app.clock!.runFor(290);
    expect(shows(app, "Loading…")).toBe(false);
    await app.clock!.runFor(20);
    expect(shows(app, "Loading…")).toBe(true);
    slow.answer(part([message(1, "Go")]));
    await app.waitUntil(() => shows(app, "Go"));

    expect(shows(app, "Loading…")).toBe(false);
  });

  test("of a slower session does not show in the place of a faster one", async () => {
    const slow = slowly();
    const other = session({ id: "s2", title: "Write a page" });
    const { app } = await openSession(
      { earlier: (id) => (id === "s1" ? slow.earlier() : part([message(1, "From the second")])) },
      { sessions: [session(), other] },
    );

    await app.press("role:treeitem[/^Write a page/]");
    slow.answer(part([message(1, "From the first")]));
    await app.wait(50);

    expect(shows(app, "From the second")).toBe(true);
    expect(shows(app, "From the first")).toBe(false);
  });
});

describe("what goes wrong in a session", () => {
  const NOT_SAVED = "EvoMix could not save what the agent did, so it stopped the agent.";

  test("is read aloud when it happens, and not when it is old", async () => {
    const said: string[] = [];
    const announce = (text: string) => said.push(text);
    const { report } = await openSession(part([message(1, "Go"), failure(2, "Old")]), {
      modules: { nsh: { announce } },
    });

    await report("s1", { rows: [failure(3, "No network\nTry it later"), end(4, "ended")] });

    expect(said).toEqual(["No network", "Codex ended unexpectedly."]);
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
    const { app, report } = await openSession(part([message(1, "Go")]));

    await report("s1", { problem: DISK_FULL });
    expect(shows(app, NOT_SAVED)).toBe(true);
    expect(shows(app, "disk is full")).toBe(true);
    await app.type("label:Message Codex", "Again");
    await app.press("role:button[Send]");
    expect(shows(app, NOT_SAVED)).toBe(false);
    await report("s1", { rows: [message(5, "Again")] });

    expect(shows(app, "Again")).toBe(true);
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

      expect(app.count("role:button[Send Again]")).toBe(isThere ? 1 : 0);
    });
  }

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

    await app.type("label:Message Codex", "Unsent");
    await app.press("role:button[Send Again]");
    expect(sent.map(([id, , text]) => [id, text])).toEqual([["s1", "Second"]]);
    expect(sent[0]![1]).not.toBe("m2");
    expect(app.value("label:Message Codex")).toBe("Unsent");
    await tell([session({ state: "working" })]);

    expect(app.count("role:button[Send Again]")).toBe(0);
  });
});
