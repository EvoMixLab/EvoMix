import { describe, expect, test } from "nsh/test";
import type { Problem, SessionSummary } from "evomix-native";
import { openScreens, problem, session } from "../open-screens";
import { calm } from "../requests-for-tests";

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
    const { app, asked, write } = await openDialog();

    // The host takes the blank away.
    await write("Fix the login ");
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

  test("that grows while it is being saved loses nothing if that fails", async () => {
    let finish = (_: Problem) => {};
    const answer = () => new Promise<Problem>((resolve) => (finish = resolve));
    const { app, write } = await openDialog({ answer });

    await write("The login");
    await app.submit(FIELD);
    await app.type(FIELD, " page");
    finish(FULL);
    await app.waitFor("text:EvoMix could not save the title.");

    expect(app.value(FIELD)).toBe("The login page");
  });

  test("that is being saved stays open also for New Session", async () => {
    let finish = (_: Problem) => {};
    const answer = () => new Promise<Problem>((resolve) => (finish = resolve));
    const { app } = await openDialog({ answer });
    await app.keyboard.press("x");
    await app.keyboard.press("enter");

    await app.keyboard.press("mod+n");
    await app.keyboard.press("y");
    finish(FULL);
    await app.waitFor("text:EvoMix could not save the title.");

    expect(app.value(FIELD)).toBe("xy");
  });

  test("goes on after another question has stood in front of it", async () => {
    const { app } = await openDialog({ change: { state: "working", running: true } });
    await app.keyboard.press("x");

    await app.quitRequest();
    await app.press("role:dialog[An agent is still working] >> role:button[Cancel]");
    await app.waitFor("role:dialog[An agent is still working]", { state: "gone" });
    await app.keyboard.press("y");

    expect(app.value(FIELD)).toBe("xy");
  });

  test("that the menu bar asks for once more keeps what is in the field", async () => {
    const { app } = await openDialog();
    await app.keyboard.press("x");

    await app.host.send("rename", "s1");
    await app.keyboard.press("y");

    expect(app.value(FIELD)).toBe("xy");
  });
});

describe("after the dialog, the focus goes back", () => {
  /** Opens a session, and uses only the keyboard from then on. */
  async function openWithKeys() {
    const sent: string[] = [];
    const send = (_session: string, _message: string, text: string) => {
      sent.push(text);
      return null;
    };
    const answers = { "Host.send": send };
    const { app } = await openScreens({ sessions: [session()], answers });
    const keys = async (...all: string[]) => {
      for (const key of all) await app.keyboard.press(key);
    };
    await app.press("role:treeitem[/^Fix the login, /]");
    return { app, keys, sent };
  }

  test("to the button More, if the keyboard has pressed it", async () => {
    const { app, keys } = await openWithKeys();
    /** In an open menu, only the item with the focus has a background. */
    const hasFocus = (item: string) => Boolean(app.viewStyle(item)?.backgroundColor);
    // After the list of sessions come Server and More.
    await keys("tab", "tab", "enter");
    await app.waitUntil(() => hasFocus("role:menuitem[Show in Finder]"));
    await keys("end");
    await app.waitUntil(() => hasFocus(ASK));
    await keys("enter");
    await app.waitFor(DIALOG);

    await keys("escape");
    await app.waitFor(DIALOG, { state: "gone" });
    await app.waitFor(ASK, { state: "gone" });
    await keys("enter");

    await app.waitFor(ASK);
  });

  test("to the composer, and a second Return does not send what waits there", async () => {
    const { app, keys, sent } = await openWithKeys();
    // New Session stands before the list, and the text field at the end of the window.
    await keys("shift+tab", "shift+tab", "h", "i");
    await app.host.send("rename", "s1");
    await app.waitFor(DIALOG);

    await keys("x", "enter");
    await app.waitFor(DIALOG, { state: "gone" });
    await keys("enter");
    expect(sent).toEqual([]);
    await calm(app);
    await keys("enter");

    await app.waitUntil(() => sent.length > 0);
    expect(sent).toEqual(["hi"]);
  });
});
