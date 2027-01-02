import { expect, test } from "nsh/test";
import type { SessionSummary } from "evomix-native";
import { openScreens, session } from "../open-screens";

interface Item {
  label: string;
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
  const items = menus().map(({ label, submenu }) => [
    label,
    ...submenu!.map((item) => `${item.label} ${item.shortcut}`),
  ]);

  expect(items).toEqual([
    ["File", "New Session mod+n"],
    ["Session", "Attach Files… mod+shift+a", "Stop Agent mod+."],
  ]);
});

test("Stop Agent is on only while the agent of the open session can be stopped", async () => {
  const sessions = [session({ running: true }), session({ id: "s2", title: "Rename the page" })];
  const { app, tell, menus } = await openWithMenus(sessions);
  // Found by its label: Attach Files… is the first item of the Session menu now.
  const isOff = () => menus()[1]?.submenu?.find((item) => item.label === "Stop Agent")?.disabled;
  expect(isOff()).toBe(true);

  await app.press("role:treeitem[/^Rename the page/]");
  expect(isOff()).toBe(true);
  await app.press("role:treeitem[/^Fix the login/]");
  expect(isOff()).toBe(false);
  await tell([session({ running: false })]);

  expect(isOff()).toBe(true);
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
