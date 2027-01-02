import { describe, expect, test } from "nsh/test";
import type { App } from "nsh/test";
import type { Exact, OpenRequest, Piece } from "evomix-native";
import { asks, command, exact, file, files, offer, openPanel, PANEL } from "../requests-for-tests";

const SHOW_ALL = "role:button[Show All]";
const MARK = "⟨119 KB not shown⟩";
const text = (words: string): Piece => ({ kind: "text", text: words, count: 1 });

/** A text with so much between its two ends that the host leaves it out at first. */
const cut = (start: string, end: string): Exact =>
  exact("", { pieces: [text(start)], end: [text(end)], missing: 118_500, original: null });

const path = cut("/one", "two");
const detail = { name: exact("sendsTo"), value: cut("one", "two") };
const address = { start: exact("https://"), host: exact("a.com"), end: path, technical: null };
const rules = { ...offer("rules"), texts: [cut("Bash(one", "two)")] };
const described = asks("tool", { server: exact("github"), about: cut("one", "two") });

const KINDS: [string, OpenRequest, string][] = [
  ["a reason", command({ reason: cut("one", "two") }), `one${MARK}two`],
  ["a detail", command({ details: [detail] }), `sendsTo: one${MARK}two`],
  ["the folder of a command", command({ folder: path }), `/one${MARK}two`],
  ["an address", asks("fetch", { address }), `a.com/one${MARK}two`],
  ["a path to read", asks("read", { text: path }), `/one${MARK}two`],
  ["the path of a file", files([file({ path })]), `/one${MARK}two`],
  ["a rule", command({ offers: [rules] }), `Bash(one${MARK}two)`],
  ["what a server says", described, `one${MARK}two`],
];

const inPanel = (app: App) => app.texts(PANEL).join("\n");

describe("a text that is too long to show at once", () => {
  for (const [name, request, shown] of KINDS) {
    test(`says in its place how much of it is missing: ${name}`, async () => {
      const { app, read } = await openPanel({ 2: request });

      expect(inPanel(app)).toContain(shown);
      expect(app.count(SHOW_ALL)).toBe(1);
      await app.press(SHOW_ALL);

      expect(read).toEqual([[2, false], [2, true]]);
    });
  }

  test("has one button for all of them, and none once everything shows", async () => {
    const whole = { reason: exact("one and two"), details: [{ ...detail, value: exact("one") }] };
    const answer = async (_session: string, _number: number, isWhole: boolean) => ({
      request: isWhole ? command(whole) : command({ reason: cut("one", "two"), details: [detail] }),
      problem: null,
    });
    const { app } = await openPanel({ 2: command() }, { answers: { "Host.request": answer } });

    expect(app.count(SHOW_ALL)).toBe(1);
    await app.press(SHOW_ALL);
    await app.waitUntil(() => inPanel(app).includes("one and two"));

    expect(app.count(SHOW_ALL)).toBe(0);
  });
});
