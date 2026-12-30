import { describe, expect, test } from "nsh/test";
import type { App } from "nsh/test";
import type { NewSession, Problem } from "evomix-native";
import { openScreens, problem, session } from "../open-screens";

const COMPOSER = "label:What should the agent do?";
const SEND = "role:button[Send]";
const FULL = problem("database", null, "disk is full");

const SETUP = { session: "n1", folder: "/code/web-shop", agent: "codex", model: null };

/** What the storage has before the app opens. */
const kept = (text: string) => ({
  "draft.new": JSON.stringify({ text, message: "m1", setup: SETUP }),
});

function stored(app: App): { text: string; message: string; setup: typeof SETUP } {
  return JSON.parse(app.storage()["draft.new"] ?? "null");
}

/** A host that answers only when the test says so. */
function slowHost() {
  const asked: NewSession[] = [];
  const answers: ((problem: Problem | null) => void)[] = [];
  const start = (session: NewSession) => {
    asked.push(session);
    return new Promise<Problem | null>((resolve) => answers.push(resolve));
  };
  return { asked, answer: (refusal: Problem | null) => answers.shift()!(refusal), start };
}

describe("unsent text", () => {
  test("is stored 300 ms after the last key", async () => {
    const { app } = await openScreens({ sessions: [], storage: kept("") });

    await app.type(COMPOSER, "Fix");
    await app.clock!.runFor(200);
    await app.type(COMPOSER, " it");
    await app.clock!.runFor(290);
    expect(stored(app).text).toBe("");
    await app.clock!.runFor(20);

    expect(stored(app).text).toBe("Fix it");
    expect(stored(app).setup.folder).toBe("/code/web-shop");
  });

  test("is stored at once when another page opens, and is there again", async () => {
    const { app } = await openScreens({ sessions: [], storage: kept("") });

    await app.type(COMPOSER, "Fix it");
    await app.press("role:button[Server]");
    expect(stored(app).text).toBe("Fix it");
    await app.press("role:button[New Session]");

    expect(app.value(COMPOSER)).toBe("Fix it");
  });

  test("is there after a restart, also when the host does not know it", async () => {
    const { app } = await openScreens({ sessions: [session()], storage: kept("Fix it") });

    expect(app.value(COMPOSER)).toBe("Fix it");
    expect(app.count("role:button[web-shop]")).toBe(1);
  });

  test("of another version is there, with the choices that this one knows", async () => {
    const folder = "/code/web-shop";
    const other = { agent: "another", model: { id: "x", name: "X" } };
    for (const [draft, text, button] of [
      ["{", "", "Choose a Folder"],
      ["null", "", "Choose a Folder"],
      [{ text: 1 }, "", "Choose a Folder"],
      [{ text: "Fix it" }, "Fix it", "Choose a Folder"],
      [{ text: "Fix it", message: "m1", setup: { folder: 1 } }, "Fix it", "Choose a Folder"],
      [{ text: "Fix it", message: "m1", setup: { session: "n1", folder } }, "Fix it", "web-shop"],
      [{ text: "Fix it", message: "m1", setup: { ...SETUP, ...other } }, "Fix it", "Default Model"],
    ] as const) {
      const stored = typeof draft === "string" ? draft : JSON.stringify(draft);
      const { app } = await openScreens({ sessions: [], storage: { "draft.new": stored } });

      expect(app.value(COMPOSER)).toBe(text);
      expect(app.count(`role:button[${button}]`)).toBe(1);
    }
  });

  test("goes when the host has started its session already", async () => {
    const { app, tell } = await openScreens({ sessions: [], storage: kept("Fix it") });

    await tell([session({ id: "n1" })]);

    expect(app.value(COMPOSER)).toBe("");
    expect(stored(app).text).toBe("");
    // The choices stay for the next session.
    expect(stored(app).setup.folder).toBe("/code/web-shop");
    expect(stored(app).setup.session).not.toBe("n1");
  });
});

describe("a text on its way to the host", () => {
  test("stays stored until the host has it", async () => {
    const { answer, asked, start } = slowHost();
    const { app } = await openScreens({
      sessions: [],
      storage: kept("Fix it"),
      answers: { "Host.start": start },
    });

    await app.press(SEND);
    expect(app.value(COMPOSER)).toBe("");
    const { session: id, ...choices } = SETUP;
    expect(asked).toEqual([{ id, ...choices, message: "m1", text: "Fix it" }]);
    expect(stored(app)).toEqual({ text: "Fix it", message: "m1", setup: SETUP });
    answer(null);
    await app.waitUntil(() => stored(app).text === "");

    expect(stored(app).setup.folder).toBe("/code/web-shop");
  });

  test("keeps the next one from being sent", async () => {
    const { asked, start } = slowHost();
    const { app } = await openScreens({
      sessions: [],
      storage: kept("Fix it"),
      answers: { "Host.start": start },
    });

    await app.press(SEND);
    await app.type(COMPOSER, "And this");

    expect(app.accessibility(SEND)?.disabled).toBe(true);
    expect(asked.length).toBe(1);
  });

  test("is stored together with what was typed since", async () => {
    const { answer, start } = slowHost();
    const { app } = await openScreens({
      sessions: [],
      storage: kept("first"),
      answers: { "Host.start": start },
    });

    await app.press(SEND);
    await app.type(COMPOSER, "second");
    await app.clock!.runFor(310);
    expect(stored(app).text).toBe("first\nsecond");
    expect(stored(app).message).not.toBe("m1");
    answer(null);
    await app.waitUntil(() => stored(app).text === "second");

    expect(app.value(COMPOSER)).toBe("second");
  });

  test("comes back above what was typed since", async () => {
    const { answer, start } = slowHost();
    const { app } = await openScreens({
      sessions: [],
      storage: kept("first"),
      answers: { "Host.start": start },
    });

    await app.press(SEND);
    await app.type(COMPOSER, "second");
    answer(FULL);
    await app.waitUntil(() => app.value(COMPOSER) === "first\nsecond");

    expect(stored(app).text).toBe("first\nsecond");
    expect(stored(app).message).not.toBe("m1");
  });

  test("keeps its identifiers until it changes", async () => {
    const asked: NewSession[] = [];
    let refusal = FULL;
    const start = async (session: NewSession) => {
      asked.push(session);
      return refusal;
    };
    const { app } = await openScreens({
      sessions: [],
      storage: kept("Fix it"),
      answers: { "Host.start": start },
    });
    const ids = () => asked.map(({ id, message }) => `${id} ${message}`);

    await app.press(SEND);
    await app.press(SEND);
    expect(ids()).toEqual(["n1 m1", "n1 m1"]);
    await app.type(COMPOSER, "!");
    refusal = problem("reused", null);
    await app.press(SEND);
    await app.press(SEND);

    expect(asked.map(({ text }) => text)).toEqual(["Fix it", "Fix it", "Fix it!", "Fix it!"]);
    // With "reused", another attempt has to be another message.
    expect(new Set(ids()).size).toBe(3);
  });
});

describe("storage without room", () => {
  const filler = "x".repeat(5 * 1024 * 1024 - 1_000);

  test("says so until the text fits or is sent", async () => {
    const { app } = await openScreens({ sessions: [], storage: { ...kept(""), filler } });
    const notice = "text:EvoMix cannot keep this text until you send it.";

    await app.type(COMPOSER, "x".repeat(2_000));
    await app.clock!.runFor(310);
    expect(app.count(notice)).toBe(1);
    await app.press(SEND);

    expect(app.count(notice)).toBe(0);
    expect(stored(app).text).toBe("");
  });
});
