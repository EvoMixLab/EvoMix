import { describe, expect, test } from "nsh/test";
import { openGallery } from "../gallery/open-gallery";
import { openEdges, openToolNotes } from "./open-edges";

const TESTS = "role:button[Run tests, cargo test, Done]";
const READ = "role:button[Read files, src/main.rs, Running]";
const DEPLOY = "role:button[Deploy, Stopped]";
const WAITING = "role:button[Install packages, pnpm add --save-dev vitest, Needs an answer]";
const REFUSED = "role:button[Install packages, npm install --save-dev vitest, Refused]";

describe("tool calls", () => {
  test("a tool call is open when the screen says so", async () => {
    const app = await openGallery();

    for (const shown of [1, 0]) {
      await app.press(TESTS);
      expect(app.count("text:test result: ok. 12 passed")).toBe(shown);
    }
  });

  test("a tool call that is given open is open, and a press alone does not change it", async () => {
    const app = await openEdges();

    expect(app.texts()).toContain("Held open text");
    expect(app.texts()).not.toContain("Held closed text");

    await app.press("role:button[Held open, Done]");
    await app.press("role:button[Held closed, Done]");

    expect(app.texts()).toContain("Held open text");
    expect(app.texts()).not.toContain("Held closed text");
  });

  test("a tool call that still runs can be opened, and says it has no output yet", async () => {
    const app = await openGallery();

    await app.press(READ);

    expect(app.accessibility(READ)?.expanded).toBe(true);
    expect(app.texts()).toContain("Nothing yet.");
  });

  test("a tool call that was cut off is stopped", async () => {
    const app = await openGallery();

    expect(app.count(DEPLOY)).toBe(1);
    expect(app.texts()).toContain("Stopped");
  });

  test("a tool call that waits says so, and one that was refused too", async () => {
    const app = await openGallery();

    expect(app.count(WAITING)).toBe(1);
    expect(app.count(REFUSED)).toBe(1);
    expect(app.texts(WAITING)[0]).toContain("Needs an answer");
    expect(app.texts(REFUSED)[0]).toContain("Refused");
  });

  test("a note that gives more than the status shows while the call is closed, and stays when it opens", async () => {
    const app = await openGallery();
    const note = "text:You refused this: We use pnpm here";
    const below = () => app.layout(note)!.y - app.layout(REFUSED)!.y;

    const closed = below();
    expect(closed).toBeGreaterThanOrEqual(app.layout(REFUSED)!.height);
    await app.press(REFUSED);

    await app.waitUntil(() => below() > closed);
    expect(app.count(`${REFUSED} >> ${note}`)).toBe(0);
  });

  test("a closed call with a note and no flag shows no note", async () => {
    const app = await openToolNotes();

    expect(app.texts()).not.toContain("You refused this: We use pnpm here");
  });

  test("the same closed call shows its note once the screen says the note gives more", async () => {
    const app = await openToolNotes();

    await app.press("role:button[Say more]");

    expect(app.texts()).toContain("You refused this: We use pnpm here");
  });

  test("an open call shows its note", async () => {
    const app = await openToolNotes();

    expect(app.texts()).toContain("You refused this.");
  });
});
