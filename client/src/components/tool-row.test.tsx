import { describe, expect, test } from "nsh/test";
import type { ToolText } from "evomix-native";
import { openScreens, session } from "../open-screens";
import { DISK_FULL, part, tool, toolText } from "../rows-for-tests";

const CALL = "role:button[/^shell, step 1/]";
const COPY_ALL = "role:button[Copy All]";

/** Opens a session with one tool call. Its input is in event 1, and its output in event 2. */
async function openCall(texts: Record<number, ToolText>, isRunning = false) {
  const asked: { event: number; whole: boolean }[] = [];
  const row = isRunning ? tool(1, { status: "running", output: null }) : tool(1);
  const screens = await openScreens({
    sessions: [session()],
    earlier: () => part([row]),
    toolText: (question) => {
      asked.push(question);
      return texts[question.event]!;
    },
  });
  await screens.app.press("role:treeitem[/^Fix the login/]");
  const { app } = screens;
  /** Everything below the line of the call. */
  const opened = () => {
    const shown = app.texts();
    return shown.slice(shown.indexOf("Input"));
  };
  return { ...screens, asked, opened };
}

describe("a tool call", () => {
  test("shows its input and output after a press, and hides them after another", async () => {
    const { app, asked, opened } = await openCall({ 1: toolText("npm test"), 2: toolText("ok") });

    expect(asked).toEqual([]);
    await app.press(CALL);
    expect(opened()).toEqual(["Input", "npm test", "Output", "ok"]);
    await app.press(CALL);
    await app.waitUntil(() => app.count("text:Input") === 0);
    await app.press(CALL);

    expect(opened()).toEqual(["Input", "npm test", "Output", "ok"]);
    expect(asked.map(({ event }) => event)).toEqual([1, 2]);
  });

  test("shows its output as soon as it is there, if it is open", async () => {
    const texts = { 1: toolText("npm test"), 9: toolText("ok") };
    const { app, opened, report } = await openCall(texts, true);

    await app.press(CALL);
    expect(opened()).toEqual(["Input", "npm test", "Output", "Nothing yet."]);
    await report("s1", { tools: [{ row: 1, status: "done", output: 9 }] });

    expect(opened()).toEqual(["Input", "npm test", "Output", "ok"]);
  });

  test("says that there was no output", async () => {
    const { app, opened } = await openCall({ 1: toolText("true"), 2: toolText("") });

    await app.press(CALL);

    expect(opened()).toEqual(["Input", "true", "Output", "No output."]);
  });

  test("shows the beginning and the end of a long output, and copies all of it", async () => {
    const texts = { 1: toolText("cat log"), 2: toolText("one", { end: "nine", missing: 118_400 }) };
    const { app, asked, opened } = await openCall(texts);

    await app.press(CALL);
    expect(opened().slice(2)).toEqual([
      "Output",
      "one",
      "119 KB are not shown.",
      "Copy All",
      "nine",
    ]);
    texts[2] = toolText("one, two, nine");
    await app.press(COPY_ALL);

    expect(asked.at(-1)).toEqual({ event: 2, whole: true });
    expect(app.clipboard()).toBe("one, two, nine");
    // The whole text could be too long to show.
    expect(app.count(COPY_ALL)).toBe(1);
  });

  test("whose output cannot be read can be tried again", async () => {
    const texts = { 1: toolText("npm test"), 2: toolText("", { problem: DISK_FULL }) };
    const { app, opened } = await openCall(texts);

    await app.press(CALL);
    expect(opened()).toEqual([
      "Input",
      "npm test",
      "Output",
      "EvoMix cannot read this part of the session.",
      "disk is full",
      "Try Again",
    ]);
    texts[2] = toolText("ok");
    await app.press("role:button[Try Again]");

    expect(opened()).toEqual(["Input", "npm test", "Output", "ok"]);
  });

  test("says why its output cannot be copied", async () => {
    const texts = { 1: toolText("cat log"), 2: toolText("one", { end: "nine", missing: 5_000 }) };
    const { app, opened } = await openCall(texts);

    await app.press(CALL);
    texts[2] = toolText("", { problem: DISK_FULL });
    await app.press(COPY_ALL);

    expect(opened()).toContain("disk is full");
    expect(app.clipboard()).toBeNull();
  });
});
