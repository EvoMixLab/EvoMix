import { describe, expect, test } from "nsh/test";
import type { AccessibilityNode, App } from "nsh/test";
import { at, openScreens, session } from "../open-screens";

/** Every line of the list as it is read aloud. */
function lines(app: App) {
  const names: string[] = [];
  const visit = (view: AccessibilityNode) => {
    if (view.role === "treeitem") names.push(view.name);
    view.children.forEach(visit);
  };
  visit(app.accessibility()!);
  return names;
}

describe("the list of sessions", () => {
  test("a line says title, state, folder and time", async () => {
    const yesterday = at(29, 9, 0);
    const { app } = await openScreens({
      sessions: [
        session({ id: "1", state: "working", lastMessage: at(30, 14, 32) }),
        session({ id: "2", state: "needsAnswer", folder: "/code/notes", lastMessage: yesterday }),
        session({ id: "3", state: "finished", lastMessage: at(28, 9, 0) }),
        session({ id: "4", state: "stopped", lastMessage: at(27, 9, 0) }),
        session({ id: "5", state: "failed", lastMessage: new Date(2025, 11, 28).getTime() }),
      ],
    });

    expect(lines(app)).toEqual([
      "Fix the login, Working · web-shop, 14:32",
      "Fix the login, Needs an answer · notes, Yesterday",
      "Fix the login, Finished · web-shop, Dec 28",
      "Fix the login, Stopped · web-shop, Dec 27",
      "Fix the login, Failed · web-shop, Dec 28, 2025",
    ]);
  });

  test("the time follows the settings of the person", async () => {
    const { app } = await openScreens({ sessions: [session()] });

    await app.setLocaleSettings({ hourCycle: "h12" });

    expect(lines(app)[0]).toMatch(/, 2:32\sPM$/);
  });

  test("today becomes Yesterday at midnight", async () => {
    const { app } = await openScreens({ sessions: [session()] });

    await app.clock!.runFor(29_000);
    expect(lines(app)).toEqual(["Fix the login, Finished · web-shop, 14:32"]);
    await app.clock!.runFor(2_000);
    expect(lines(app)).toEqual(["Fix the login, Finished · web-shop, Yesterday"]);
    await app.clock!.fastForward(24 * 60 * 60_000);
    expect(lines(app)).toEqual(["Fix the login, Finished · web-shop, Dec 30, 2026"]);
  });

  test("a Mac that slept over midnight shows the new day when it wakes up", async () => {
    const { app } = await openScreens({ sessions: [session()] });

    // The clock of the timers stands still while the Mac sleeps.
    app.clock!.setSystemTime(at(31, 8, 0));
    await app.wake();

    expect(lines(app)).toEqual(["Fix the login, Finished · web-shop, Yesterday"]);
  });

  test("the newest message is first, and a change of state moves nothing", async () => {
    const older = session({ id: "older", title: "Older", lastMessage: at(30, 9, 0) });
    const newer = session({ id: "newer", title: "Newer", lastMessage: at(30, 10, 0) });
    const { app, tell } = await openScreens({ sessions: [older, newer] });
    const titles = () => app.texts().filter((text) => ["New", "Newer", "Older"].includes(text));

    expect(titles()).toEqual(["Newer", "Older"]);
    await tell([{ ...older, state: "working" }]);
    expect(titles()).toEqual(["Newer", "Older"]);
    await tell([{ ...older, lastMessage: at(30, 11, 0) }]);
    expect(titles()).toEqual(["Older", "Newer"]);
    await tell([session({ id: "new", title: "New", lastMessage: at(30, 12, 0) })]);
    expect(titles()).toEqual(["New", "Older", "Newer"]);
  });

  test("a change among 2,000 sessions is as much work as among 20", async () => {
    const layouts = [];
    for (const count of [20, 2_000]) {
      const sessions = Array.from({ length: count }, (_, index) =>
        session({ id: `s${index}`, title: `Session ${index}`, lastMessage: at(30, 9, 0) - index }),
      );
      const { app, tell } = await openScreens({ sessions });
      const before = app.workCounts().layouts;
      await tell([{ ...sessions[3]!, state: "working" }]);
      expect(app.count("role:treeitem[/^Session 3, Working/]")).toBe(1);
      layouts.push(app.workCounts().layouts - before);
    }
    expect(Math.abs(layouts[1]! - layouts[0]!)).toBeLessThanOrEqual(10);
  });

  test("an empty list explains how to start", async () => {
    const { app } = await openScreens({ sessions: [] });

    expect(app.texts()).toContain(
      "No sessions yet. Write what an agent should do to start the first one.",
    );
  });

  test("a start that takes long says so, and a short one says nothing", async () => {
    const { app, tell } = await openScreens();
    const opening = "text:Opening your sessions…";

    await app.clock!.runFor(290);
    expect(app.count(opening)).toBe(0);
    expect(app.count("text:/^No sessions yet/")).toBe(0);
    await app.clock!.runFor(20);
    expect(app.count(opening)).toBe(1);
    await tell([]);
    expect(app.count(opening)).toBe(0);
  });
});

describe("the icon of a session", () => {
  test("a finished session has a mark until it is opened", async () => {
    const { app, tell } = await openScreens({ sessions: [session({ state: "working" })] });

    await tell([session({ state: "finished" })]);
    expect(app.count("id:s1-icon")).toBe(1);
    await app.press("id:s1-icon");
    await app.press("role:button[Server]");
    expect(app.count("id:s1-icon")).toBe(0);
  });

  test("it keeps the mark when something else happens", async () => {
    const other = session({ id: "s2", title: "Another one" });
    const { app, tell } = await openScreens({ sessions: [session({ state: "working" }), other] });
    await tell([session({ state: "finished" })]);

    await tell([{ ...other, state: "working" }]);
    await app.press("role:treeitem[/^Another one/]");
    // Its own agent ends, too.
    await tell([session({ state: "finished", running: false })]);

    expect(app.count("id:s1-icon")).toBe(1);
  });

  test("a session that finishes while it is open gets no mark", async () => {
    const { app, tell } = await openScreens({ sessions: [session({ state: "working" })] });

    await app.press("role:treeitem[/^Fix the login/]");
    await tell([session({ state: "finished" })]);
    await app.press("role:button[Server]");

    expect(app.count("id:s1-icon")).toBe(0);
  });

  test("a session that had finished before the start has no mark", async () => {
    const { app, tell } = await openScreens({ sessions: [session({ running: true })] });
    expect(app.count("id:s1-icon")).toBe(0);

    // Its agent ends, which is no news.
    await tell([session({ running: false })]);
    expect(app.count("id:s1-icon")).toBe(0);
    // It has started and finished so fast that nobody saw it work.
    await tell([session({ lastMessage: at(30, 15, 0) })]);
    expect(app.count("id:s1-icon")).toBe(1);
  });

  test("a session that nobody knew yet can have finished already", async () => {
    const { app, tell } = await openScreens({ sessions: [] });

    await tell([session()]);

    expect(app.count("id:s1-icon")).toBe(1);
  });

  test("a stopped session has none, and the others have one", async () => {
    const { app } = await openScreens({
      sessions: [
        session({ id: "working", state: "working" }),
        session({ id: "asking", state: "needsAnswer" }),
        session({ id: "stopped", state: "stopped" }),
        session({ id: "failed", state: "failed" }),
      ],
    });

    const shown = ["working", "asking", "stopped", "failed"].filter(
      (id) => app.count(`id:${id}-icon`) === 1,
    );
    expect(shown).toEqual(["working", "asking", "failed"]);
  });
});
