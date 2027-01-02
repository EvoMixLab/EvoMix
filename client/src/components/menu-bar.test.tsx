import { expect, test } from "nsh/test";
import type { SessionSummary } from "evomix-native";
import { openScreens, session } from "../open-screens";
import { allowed, calm, command, openPanel, sameCommand } from "../requests-for-tests";

interface Item {
  /** A separator has none. */
  label?: string;
  shortcut?: string;
  disabled?: boolean;
  submenu?: Item[];
}

/** Opens the screens. `menus` returns what is in the menu bar beside the menus of nsh. */
async function openWithMenus(sessions: SessionSummary[]) {
  let shown: Item[] = [];
  const show = (items: Item[]) => void (shown = items);
  const modules = { "nsh/desktop": { "Menu.setApplicationMenu": show } };
  return { ...(await openScreens({ sessions, modules })), menus: () => shown };
}

test("the menus tell the keys", async () => {
  const { menus } = await openWithMenus([]);
  const keys = ({ label, shortcut }: Item) => [label, shortcut].filter(Boolean).join(" ");
  const items = menus().map(({ label, submenu }) => [label, ...submenu!.map(keys)]);

  expect(items).toEqual([
    ["File", "New Session mod+n"],
    [
      "Session",
      "Stop Agent mod+.",
      "Allow Once mod+alt+enter",
      "Refuse mod+alt+backspace",
      "",
      "Rename…",
    ],
  ]);
});

test("Stop Agent is on only while the agent of the open session can be stopped", async () => {
  const sessions = [session({ running: true }), session({ id: "s2", title: "Rename the page" })];
  const { app, tell, menus } = await openWithMenus(sessions);
  const isOff = () => menus()[1]?.submenu?.[0]?.disabled;
  expect(isOff()).toBe(true);

  await app.press("role:treeitem[/^Rename the page/]");
  expect(isOff()).toBe(true);
  await app.press("role:treeitem[/^Fix the login/]");
  expect(isOff()).toBe(false);
  await tell([session({ running: false })]);

  expect(isOff()).toBe(true);
});

test("Rename is on while a session is open, and nothing of EvoMix asks first", async () => {
  const { app, menus } = await openWithMenus([session({ state: "working", running: true })]);
  const isOff = () => menus()[1]?.submenu?.at(-1)?.disabled;
  expect(isOff()).toBe(true);

  await app.press("role:treeitem[/^Fix the login/]");
  expect(isOff()).toBe(false);
  await app.press("role:button[More]");
  await app.press("role:menuitem[Rename…]");
  expect(isOff()).toBe(true);
  await app.press("role:button[Cancel]");
  expect(isOff()).toBe(false);
  await app.quitRequest();
  expect(isOff()).toBe(true);
  await app.press("role:button[Cancel]");
  expect(isOff()).toBe(false);
  await app.press("role:button[Server]");

  expect(isOff()).toBe(true);
});

test("New Session goes on without the title that somebody was about to write", async () => {
  const { app } = await openScreens({ sessions: [session()] });
  await app.press("role:treeitem[/^Fix the login/]");
  await app.press("role:button[More]");
  await app.press("role:menuitem[Rename…]");
  await app.waitFor("role:dialog[Rename Session]");

  await app.keyboard.press("mod+n");
  await app.waitFor("role:dialog[Rename Session]", { state: "gone" });
  await app.keyboard.press("x");

  expect(app.value("label:What should the agent do?")).toBe("x");
});

test("New Session opens the window again after somebody has closed it", async () => {
  const { app } = await openScreens({ sessions: [session()] });
  await app.press("role:treeitem[/^Fix the login/]");
  await app.window("main").pressClose();
  expect(app.windowIds()).toEqual([]);

  await app.keyboard.press("mod+n");

  await app.waitUntil(() => app.windowIds().length === 1);
  expect(app.texts()).toContain("What should the agent do?");
});

test("the menu Session says what the buttons of the open request say", async () => {
  let shown: Item[] = [];
  const show = (items: Item[]) => void (shown = items);
  const modules = { "nsh/desktop": { "Menu.setApplicationMenu": show } };
  const { app, given, wait } = await openPanel(
    { 2: command({ offers: [sameCommand] }) },
    { modules },
  );
  const items = () =>
    shown[1]!.submenu!.slice(1, 3).map(({ label, disabled }) => [label, Boolean(disabled)]);

  await app.waitUntil(() => !items()[0]![1]);
  expect(items()).toEqual([["Allow Once", false], ["Refuse", false]]);
  // The window is minimized, and so nobody sees the request.
  await app.setLifecycle("background");
  expect(items()).toEqual([["Allow Once", true], ["Refuse", true]]);
  await app.setLifecycle("active");
  await calm(app);
  await app.press("role:checkbox[Allow exactly this command for this session]");
  expect(items()).toEqual([["Allow for This Session", false], ["Refuse", false]]);
  await app.press("role:button[More Ways to Refuse]");
  await app.press("role:menuitem[Refuse with a Reason…]");
  await app.waitFor("label:What should Codex do instead?");
  expect(items()).toEqual([["Refuse and Go On", false], ["Back", false]]);
  // Nothing of the menus but their texts reaches a test. The keys call the same functions.
  await app.keyboard.press("mod+alt+backspace");
  expect(items()).toEqual([["Allow for This Session", false], ["Refuse", false]]);
  await calm(app);
  await app.keyboard.press("mod+alt+enter");
  await app.waitUntil(() => given.length > 0);
  await wait([]);

  expect(given).toEqual([[2, allowed(0)]]);
  expect(items()).toEqual([["Allow Once", true], ["Refuse", true]]);
});

test("the keys of a request are off while its session gets a new title", async () => {
  let shown: Item[] = [];
  const show = (items: Item[]) => void (shown = items);
  const modules = { "nsh/desktop": { "Menu.setApplicationMenu": show } };
  const { app } = await openPanel({ 2: command() }, { modules });
  const areOff = () => shown[1]!.submenu!.slice(1, 3).map(({ disabled }) => Boolean(disabled));
  await app.waitUntil(() => !areOff()[0]);

  await app.press("role:button[More]");
  await app.press("role:menuitem[Rename…]");
  expect(areOff()).toEqual([true, true]);
  await app.press("role:button[Cancel]");

  expect(areOff()).toEqual([false, false]);
});
