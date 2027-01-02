import { describe, expect, test } from "nsh/test";
import type { App } from "nsh/test";
import type { SessionSummary } from "evomix-native";
import { openScreens, session } from "../open-screens";
import type { ScreenOptions } from "../open-screens";
import {
  calm,
  command,
  COMPOSER,
  exact,
  isOnTitle,
  PANEL,
  reachComposer,
  shows,
  stepBack,
} from "../requests-for-tests";
import { LARGE, part, PICTURE, withPicture } from "../rows-for-tests";

const NEXT_KEYS = "mod+shift+j";
const LINE = "role:button[/sessions? needs? an answer$/]";
const SERVER = "role:button[Server]";
const ONE_WORKS = "role:dialog[/still working/]";

/** A session that waits for answers to these requests since then. */
const waits = (id: string, waitsSince: number, ...requests: number[]) =>
  session({ id, title: `Session ${id}`, state: "needsAnswer", requests, waitsSince });

/** Opens the screens. Each request is a command that names its session and its number. */
function openWaiting(sessions: SessionSummary[], options: ScreenOptions = {}) {
  const request = async (id: string, number: number) => ({
    request: command({ text: exact(`echo ${id} ${number}`) }),
    problem: null,
  });
  return openScreens({ sessions, ...options, answers: { "Host.request": request } });
}

const line = (app: App) => app.accessibility(LINE)?.name;

/** The text field of a new session has the focus at first. Server and the list stand before it. */
const reachLine = (app: App) => stepBack(app, 3);

describe("the line above the list", () => {
  test("counts the sessions that need an answer and do not show it", async () => {
    const { app, tell } = await openWaiting([waits("s1", 10, 2), session({ id: "s2" })]);

    expect(line(app)).toBe("1 session needs an answer");
    await tell([waits("s2", 20, 2)]);
    expect(line(app)).toBe("2 sessions need an answer");
    await app.press("role:treeitem[/^Session s1/]");
    expect(line(app)).toBe("1 more session needs an answer");
    await tell([waits("s3", 30, 2, 3)]);
    expect(line(app)).toBe("2 more sessions need an answer");
    await tell([session({ id: "s2" }), session({ id: "s3" })]);
    expect(app.count(LINE)).toBe(0);
    await app.press(SERVER);

    expect(line(app)).toBe("1 session needs an answer");
  });

  test("leads to the session that has waited longest, with the focus on its request", async () => {
    const sessions = [waits("s1", 30, 2), waits("s2", 10, 5), waits("s3", 20, 7)];
    const { app } = await openWaiting(sessions);

    await app.press(LINE);
    await app.waitUntil(() => shows(app, "echo s2 5"));
    expect(line(app)).toBe("2 more sessions need an answer");
    expect(await isOnTitle(app)).toBe(true);
    await calm(app);
    await app.press(LINE);

    await app.waitUntil(() => shows(app, "echo s3 7"));
  });

  test("passes the focus on to the request, also when it goes away itself", async () => {
    const { app } = await openWaiting([waits("s1", 10, 2)]);

    await reachLine(app);
    await app.keyboard.press("enter");
    await app.waitUntil(() => shows(app, "echo s1 2"));

    expect(app.count(LINE)).toBe(0);
    expect(await isOnTitle(app)).toBe(true);
  });

  test("gives the focus to the list when nobody has to answer any more", async () => {
    const { app, tell } = await openWaiting([waits("s1", 10, 2)]);
    await reachLine(app);

    await tell([session({ id: "s1", title: "Session s1" })]);
    await app.waitFor(LINE, { state: "gone" });
    await app.keyboard.press("down");

    await app.waitFor(COMPOSER);
  });

  test("gives the focus to the list once the question is gone behind which it has gone", async () => {
    const working = session({ id: "s2", title: "Session s2", state: "working" });
    const { app, tell } = await openWaiting([waits("s1", 10, 2), working]);
    await reachLine(app);
    await app.quitRequest();
    await app.waitFor(ONE_WORKS);

    await tell([session({ id: "s1", title: "Session s1" })]);
    await app.press(`${ONE_WORKS} >> role:button[Cancel]`);
    await app.waitFor(ONE_WORKS, { state: "gone" });
    await app.keyboard.press("down");

    await app.waitFor(COMPOSER);
  });

  test("leads to one session, also after a double click", async () => {
    const { app } = await openWaiting([waits("s1", 10, 2), waits("s2", 20, 7)]);

    await app.press(LINE);
    await app.press(LINE);
    await app.waitUntil(() => app.count(PANEL) === 1);

    expect(shows(app, "echo s1 2")).toBe(true);
  });

  test("is read aloud when one more session begins to need an answer", async () => {
    const said: string[] = [];
    const announce = (text: string) => said.push(text);
    const sessions = [session({ id: "s1", title: "Session s1" }), session({ id: "s2" })];
    const { app, tell } = await openWaiting(sessions, { modules: { nsh: { announce } } });
    await app.press("role:treeitem[/^Session s1/]");

    await tell([waits("s2", 10, 2)]);
    expect(said).toEqual(["1 session needs an answer"]);
    // Its panel says what the open session asks.
    await tell([waits("s1", 20, 2)]);
    await app.waitUntil(() => said.length > 1);
    expect(said[1]).toBe("Codex wants to run a command: echo s1 2");
    // Nothing begins when somebody leaves a session that waits, or when it asks for more.
    await app.press(SERVER);
    await tell([waits("s2", 10, 2, 3)]);
    expect(said.length).toBe(2);
    await tell([waits("s3", 30, 2)]);

    expect(said.slice(2)).toEqual(["3 sessions need an answer"]);
  });
});

describe("Go to Next Request", () => {
  test("goes through all open requests, the session that has waited longest first", async () => {
    const sessions = [waits("s1", 30, 2), waits("s2", 10, 4, 6), session({ id: "s3" })];
    const { app } = await openWaiting(sessions);

    for (const request of ["s2 4", "s2 6", "s1 2", "s2 4"]) {
      await app.keyboard.press(NEXT_KEYS);
      await app.waitUntil(() => shows(app, `echo ${request}`));
      expect(app.count(PANEL)).toBe(1);
    }
  });

  test("gives the focus to the title also if no other request is open", async () => {
    const { app } = await openWaiting([waits("s1", 10, 2)]);
    await app.press("role:treeitem[/^Session s1/]");
    await app.waitUntil(() => shows(app, "echo s1 2"));
    await reachComposer(app);
    await app.keyboard.press("a");
    expect(app.value(COMPOSER)).toBe("a");

    await app.keyboard.press(NEXT_KEYS);

    expect(await isOnTitle(app)).toBe(true);
    expect(app.value(COMPOSER)).toBe("a");
  });

  test("puts a large picture away that stands in front of the request", async () => {
    const earlier = () => part([withPicture(1)]);
    const { app } = await openWaiting([waits("s1", 10, 2)], { earlier });
    await app.press("role:treeitem[/^Session s1/]");
    await app.press(PICTURE);
    await app.waitFor(LARGE);

    await app.keyboard.press(NEXT_KEYS);
    await app.waitFor(LARGE, { state: "gone" });

    expect(await isOnTitle(app)).toBe(true);
  });

  test("opens the window again after somebody has closed it", async () => {
    const { app } = await openWaiting([waits("s1", 10, 2)]);
    await app.window("main").pressClose();
    expect(app.windowIds()).toEqual([]);

    await app.keyboard.press(NEXT_KEYS);
    await app.waitUntil(() => app.windowIds().length === 1);

    await app.waitUntil(() => shows(app, "echo s1 2"));
  });

  test("passes over no request that nobody can see", async () => {
    const earlier = () => part([withPicture(1)]);
    const { app } = await openWaiting([waits("s1", 10, 2, 5)], { earlier });
    await app.press("role:treeitem[/^Session s1/]");
    await app.waitUntil(() => shows(app, "echo s1 2"));
    await app.press(PICTURE);
    await app.waitFor(LARGE);

    await app.keyboard.press(NEXT_KEYS);
    await app.waitFor(LARGE, { state: "gone" });
    expect(shows(app, "echo s1 2")).toBe(true);
    await app.window("main").pressClose();
    await app.keyboard.press(NEXT_KEYS);
    await app.waitUntil(() => app.windowIds().length === 1);

    await app.waitUntil(() => app.count(PANEL) === 1);
    expect(shows(app, "echo s1 2")).toBe(true);
    // The window is minimized.
    await app.setLifecycle("background");
    await app.keyboard.press(NEXT_KEYS);
    await app.setLifecycle("active");

    expect(shows(app, "echo s1 2")).toBe(true);
  });
});
