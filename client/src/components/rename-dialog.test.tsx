import { describe, expect, test } from "nsh/test";
import type { Problem, SessionSummary } from "evomix-native";
import { openScreens, problem, session } from "../open-screens";

const MORE = "role:button[More]";
const ASK = "role:menuitem[Rename…]";
const DIALOG = "role:dialog[Rename Session]";
const FIELD = "label:Title";
const RENAME = "role:button[Rename]";
const CANCEL = "role:button[Cancel]";
const FULL = problem("database", "/data/sessions.db", "the disk is full");

interface Given {
  /** Differences from the session "Fix the login". */
  change?: Partial<SessionSummary>;
  answer?: () => Problem | null | Promise<Problem | null>;
}

/** Opens the dialog with *More*. `asked` has what the host gets, and `said` what VoiceOver says. */
async function openDialog({ change, answer }: Given = {}) {
  const asked: [string, string][] = [];
  const said: string[] = [];
  const rename = (id: string, title: string) => {
    asked.push([id, title]);
    return answer?.() ?? null;
  };
  const screens = await openScreens({
    sessions: [session(change)],
    answers: { "Host.rename": rename },
    modules: { nsh: { announce: (text: string) => said.push(text) } },
  });
  const { app } = screens;
  await app.press("role:treeitem[/^(Fix the login|The login page), /]");
  const open = async () => {
    await app.press(MORE);
    await app.press(ASK);
    await app.waitFor(DIALOG);
  };
  await open();
  const write = async (title: string) => {
    await app.clear(FIELD);
    await app.type(FIELD, title);
  };
  return { ...screens, asked, said, open, write };
}

describe("a new title for a session", () => {
  test("replaces the old one, which is selected, and Return keeps it", async () => {
    const { app, tell, asked } = await openDialog();
    expect(app.value(FIELD)).toBe("Fix the login");

    await app.keyboard.press("x");
    expect(app.value(FIELD)).toBe("x");
    await app.keyboard.press("enter");
    await app.waitFor(DIALOG, { state: "gone" });
    await tell([session({ title: "x" })]);

    expect(asked).toEqual([["s1", "x"]]);
    expect(app.texts().filter((text) => text === "x")).toHaveLength(2);
    expect(app.texts()).not.toContain("Fix the login");
    expect(app.texts()).toContain("Codex · /code/web-shop");
  });

  test("is not kept after Escape or Cancel", async () => {
    const { app, asked, open, write } = await openDialog();

    await write("The login page");
    await app.keyboard.press("escape");
    await app.waitFor(DIALOG, { state: "gone" });
    await open();
    expect(app.value(FIELD)).toBe("Fix the login");
    await write("The login page");
    await app.press(CANCEL);
    await app.waitFor(DIALOG, { state: "gone" });

    expect(asked).toEqual([]);
  });

  test("can be empty, and then the field shows the automatic one", async () => {
    const { app, asked } = await openDialog({ change: { title: "The login page" } });
    expect(app.value(FIELD)).toBe("The login page");

    await app.clear(FIELD);
    expect(app.count("text:Fix the login")).toBe(1);
    await app.press(RENAME);
    await app.waitFor(DIALOG, { state: "gone" });

    expect(asked).toEqual([["s1", ""]]);
  });

  test("that is the same as before leaves the automatic one in place", async () => {
    const { app, asked } = await openDialog();

    await app.press(RENAME);
    await app.waitFor(DIALOG, { state: "gone" });

    expect(asked).toEqual([]);
  });

  test("has at most 200 characters", async () => {
    const { app } = await openDialog();

    await app.clear(FIELD);
    await app.paste(FIELD, { text: "👍".repeat(201) });

    expect(app.value(FIELD)).toBe("👍".repeat(200));
  });

  test("that cannot be kept stays in the field, with the reason", async () => {
    const answers = [FULL, null];
    const answer = () => answers.shift() ?? null;
    const { app, asked, said, write } = await openDialog({ answer });

    await write("The login page");
    await app.press(RENAME);
    await app.waitFor("text:EvoMix could not save the title.");
    expect(app.texts()).toContain("the disk is full");
    expect(said).toContain("EvoMix could not save the title.");
    expect(app.value(FIELD)).toBe("The login page");
    await app.press(RENAME);
    await app.waitFor(DIALOG, { state: "gone" });

    expect(asked).toEqual([["s1", "The login page"], ["s1", "The login page"]]);
  });

  test("is kept before anybody can close the dialog or press again", async () => {
    let finish = (_: null) => {};
    const answer = () => new Promise<null>((resolve) => (finish = resolve));
    const { app, asked, write } = await openDialog({ answer });

    await write("The login page");
    await app.submit(FIELD);
    await app.submit(FIELD);
    await app.keyboard.press("escape");
    expect(app.accessibility(RENAME)?.busy).toBe(true);
    expect(app.accessibility(CANCEL)?.disabled).toBe(true);
    expect(app.count(DIALOG)).toBe(1);
    finish(null);
    await app.waitFor(DIALOG, { state: "gone" });

    expect(asked).toEqual([["s1", "The login page"]]);
  });
});

test("the button More has the focus again after the dialog", async () => {
  const { app } = await openDialog();

  await app.keyboard.press("escape");
  await app.waitFor(DIALOG, { state: "gone" });
  await app.keyboard.press("enter");

  await app.waitFor(ASK);
});
