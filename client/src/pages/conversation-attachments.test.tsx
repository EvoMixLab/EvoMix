import { describe, expect, test } from "nsh/test";
import type { App } from "nsh/test";
import type { Attachment } from "evomix-native";
import { GONE, LOGIN, WHITEBOARD } from "../gallery/pictures";
import { openSession } from "../open-screens";
import { part, sent } from "../rows-for-tests";

const PICTURE = "role:button[Picture login.png]";
const REPORT = "role:button[report.pdf, PDF, 119 KB]";
const OLD = "role:button[old.png, This picture cannot be shown.]";
const SHOW_IN_FINDER = "role:button[Show in Finder]";
const CLOSE = "role:button[Close]";
const NEXT = "role:button[Next Picture]";
const FINDER_FAILED = "The Finder cannot show this.";

const login: Attachment = {
  id: "7c9e",
  kind: "picture",
  name: "login.png",
  path: "/Users/ada/Desktop/login.png",
  size: 1_500_000,
  copy: LOGIN,
};
const whiteboard: Attachment = {
  id: "3a7f",
  kind: "picture",
  name: "whiteboard.png",
  path: null,
  size: 2_000_000,
  copy: WHITEBOARD,
};
const report: Attachment = {
  id: "2b1d",
  kind: "file",
  name: "report.pdf",
  path: "/Users/ada/Documents/report.pdf",
  size: 119_000,
  copy: null,
};
const old: Attachment = { ...login, id: "5f00", name: "old.png", path: null, copy: GONE };

const isShown = (app: App, text: string) => app.texts().includes(text);

describe("what was sent with a message", () => {
  test("pictures are frames and files are cards, with the text of the message", async () => {
    const { app } = await openSession(part([sent(1, "Look at these", [login, report])]));

    await app.waitUntil(() => app.count(PICTURE) === 1);
    expect(app.count(REPORT)).toBe(1);
    expect(isShown(app, "Look at these")).toBe(true);
  });

  test("a message with no text shows only its attachments", async () => {
    const { app } = await openSession(part([sent(1, "", [report])]));

    await app.waitUntil(() => app.count(REPORT) === 1);
  });

  test("a click on a picture opens it large, and Close closes it", async () => {
    const { app } = await openSession(part([sent(1, "Look", [login])]));

    await app.press(PICTURE);
    await app.waitUntil(() => app.count(SHOW_IN_FINDER) === 1);
    await app.press(CLOSE);
    await app.waitUntil(() => app.count(SHOW_IN_FINDER) === 0);
  });

  test("pictures of one message go large one after the other", async () => {
    const { app } = await openSession(part([sent(1, "Two", [login, whiteboard])]));

    await app.press(PICTURE);
    await app.waitUntil(() => isShown(app, "1 of 2"));
    await app.press(NEXT);
    await app.waitUntil(() => isShown(app, "2 of 2"));
  });

  test("Show in Finder shows the person's own file", async () => {
    const shown: string[] = [];
    const revealPath = async (path: string) => void shown.push(path);
    const { app } = await openSession(part([sent(1, "Look", [login])]), {
      modules: { "nsh/desktop": { revealPath } },
    });

    await app.press(PICTURE);
    await app.waitUntil(() => app.count(SHOW_IN_FINDER) === 1);
    await app.press(SHOW_IN_FINDER);
    await app.waitUntil(() => shown.length === 1);

    expect(shown).toEqual(["/Users/ada/Desktop/login.png"]);
  });

  test("a file that the Finder cannot show says so", async () => {
    const revealPath = async (path: string) => {
      throw new Error(`no such file: ${path}`);
    };
    const { app } = await openSession(part([sent(1, "Look", [report])]), {
      modules: { "nsh/desktop": { revealPath } },
    });

    await app.press(REPORT);
    await app.waitUntil(() => app.dialogs().length === 1);

    const [dialog] = app.dialogs();
    expect(dialog?.title).toBe(FINDER_FAILED);
    expect(dialog?.message).toContain("/Users/ada/Documents/report.pdf");
  });

  test("a picture whose copy has gone says so in its frame", async () => {
    const { app } = await openSession(part([sent(1, "Look", [old])]));

    await app.failImages("file:///no/such/*");
    await app.waitUntil(() => app.count(OLD) === 1);
  });
});
