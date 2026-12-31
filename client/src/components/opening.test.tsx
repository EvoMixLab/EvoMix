import { describe, expect, test } from "nsh/test";
import type { AccessibilityNode, App } from "nsh/test";
import type { Problem } from "evomix-native";
import { openScreens } from "../open-screens";

const PATH = "/data/sessions.db";
const IN_USE: Problem = { code: "inUse", path: PATH, reason: null };
const DAMAGED: Problem = { code: "damaged", path: PATH, reason: "file is not a database" };
const TRY_AGAIN = "role:button[Try Again]";

function buttons(app: App) {
  const names: string[] = [];
  const visit = (view: AccessibilityNode) => {
    if (view.role === "button") names.push(view.name);
    view.children.forEach(visit);
  };
  visit(app.accessibility()!);
  return names;
}

describe("sessions that cannot be opened", () => {
  const cases: [Problem, string[], string[]][] = [
    [
      IN_USE,
      [
        "EvoMix is already open.",
        "Another copy is using your sessions. Close it, and then try again.",
      ],
      ["Quit", "Try Again"],
    ],
    [
      { code: "newer", path: PATH, reason: null },
      [
        "Your sessions need a newer EvoMix.",
        "A newer version has saved them in a new form. Update this app to open them.",
      ],
      ["Quit"],
    ],
    [
      DAMAGED,
      [
        "The file with your sessions is damaged.",
        "EvoMix has not changed it. Put back a copy from your backup, and then try again.",
        "/data/sessions.db\nfile is not a database",
      ],
      ["Show in Finder", "Try Again"],
    ],
    [
      { code: "database", path: PATH, reason: "disk is full" },
      ["EvoMix cannot open your sessions.", "/data/sessions.db\ndisk is full"],
      ["Show in Finder", "Try Again"],
    ],
    [
      { code: "database", path: null, reason: "there is no folder" },
      ["EvoMix cannot open your sessions.", "there is no folder"],
      ["Quit", "Try Again"],
    ],
  ];
  for (const [problem, texts, actions] of cases) {
    test(`${problem.code}, ${problem.reason}`, async () => {
      const { app } = await openScreens({ answers: { "Host.open": problem } });

      // Nothing else of the app is there, because it would not work.
      expect(app.texts()).toEqual([...texts, ...actions]);
      expect(buttons(app)).toEqual(actions);
    });
  }

  test("a mistake in EvoMix is a problem like any other", async () => {
    const open = () => Promise.reject(new Error("a mistake"));
    const { app } = await openScreens({ answers: { "Host.open": open } });

    const reason = "Error: a mistake";
    expect(app.texts()).toEqual([
      "EvoMix cannot open your sessions.",
      reason,
      "Quit",
      "Try Again",
    ]);
  });

  test("Try Again shows the sessions once they can be opened", async () => {
    let answer: Problem | null = IN_USE;
    const { app } = await openScreens({ answers: { "Host.open": async () => answer } });
    expect(app.texts()).toContain("EvoMix is already open.");

    answer = null;
    await app.press(TRY_AGAIN);

    expect(app.count("role:button[New Session]")).toBe(1);
    expect(app.texts()).not.toContain("EvoMix is already open.");
  });

  test("Try Again is busy until there is an answer", async () => {
    const answers: ((answer: Problem | null) => void)[] = [];
    let calls = 0;
    const open = () => {
      calls += 1;
      if (calls === 1) return Promise.resolve(IN_USE);
      return new Promise<Problem | null>((resolve) => answers.push(resolve));
    };
    const { app } = await openScreens({ answers: { "Host.open": open } });

    await app.press(TRY_AGAIN);
    expect(app.accessibility(TRY_AGAIN)?.busy).toBe(true);
    await app.press(TRY_AGAIN);
    expect(calls).toBe(2);
    answers[0]!(IN_USE);
    await app.waitUntil(() => app.accessibility(TRY_AGAIN)?.busy === false);
  });

  test("the problem is read aloud, also when it is still there", async () => {
    const said: string[] = [];
    const announce = (message: string) => said.push(message);
    const { app } = await openScreens({
      answers: { "Host.open": async () => DAMAGED },
      modules: { nsh: { announce } },
    });
    expect(said).toEqual(["The file with your sessions is damaged."]);

    await app.press(TRY_AGAIN);

    expect(said).toEqual(Array(2).fill("The file with your sessions is damaged."));
  });

  test("Quit ends the app", async () => {
    const { app } = await openScreens({ answers: { "Host.open": IN_USE } });

    await app.press("role:button[Quit]");

    expect(app.quit()).toBe(true);
  });

  test("a file that the Finder cannot show says why", async () => {
    const shown: string[] = [];
    const revealPath = async (path: string) => {
      shown.push(path);
      throw new Error("The file does not exist.");
    };
    const { app } = await openScreens({
      answers: { "Host.open": DAMAGED },
      modules: { "nsh/desktop": { revealPath } },
    });

    await app.press("role:button[Show in Finder]");

    expect(shown).toEqual([PATH]);
    const [dialog] = app.dialogs();
    expect(dialog?.title).toBe("The Finder cannot show this.");
    expect(dialog?.message).toBe(`${PATH}\nThe file does not exist.`);
  });
});
