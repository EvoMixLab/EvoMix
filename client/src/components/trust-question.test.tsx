import { describe, expect, test } from "nsh/test";
import type { NewSession, Problem } from "evomix-native";
import { CLAUDE, CODEX, openWith, problem } from "../open-screens";

const COMPOSER = "label:What should the agent do?";
const SEND = "role:button[Send]";
const QUESTION = "role:dialog[/^Do you trust the files in/]";
const NOT_TRUSTED = problem("notTrusted", "/private/code/web-shop");

describe("a folder that nobody has been asked about", () => {
  /** A host that needs a yes first. */
  function strictHost(asked: Problem = NOT_TRUSTED) {
    const calls: string[] = [];
    let isTrusted = false;
    return {
      calls,
      answers: {
        "Host.start": async ({ id, message }: NewSession) => {
          calls.push(`start ${id} ${message}`);
          return isTrusted ? null : asked;
        },
        "Host.trust": async (folder: string) => {
          calls.push(`trust ${folder}`);
          isTrusted = true;
          return null;
        },
      },
    };
  }

  test("starts after a yes, with the same identifiers", async () => {
    const { calls, answers } = strictHost();
    const { app } = await openWith("Fix it", { answers });

    await app.press(SEND);
    expect(app.count('role:dialog[Do you trust the files in "web-shop"?]')).toBe(1);
    expect(app.texts()).toContain("/private/code/web-shop");
    await app.press("role:button[Trust and Start]");

    expect(app.count(QUESTION)).toBe(0);
    expect(calls).toEqual(["start n1 m1", "trust /private/code/web-shop", "start n1 m1"]);
    expect(app.value(COMPOSER)).toBe("");
  });

  test("a second Return says no, and the text comes back without a complaint", async () => {
    const { calls, answers } = strictHost();
    const { app } = await openWith("Fix it", { answers });
    const before = app.texts();

    await app.press(COMPOSER);
    await app.keyboard.press("Enter");
    expect(app.count(QUESTION)).toBe(1);
    await app.keyboard.press("Enter");

    expect(app.count(QUESTION)).toBe(0);
    expect(calls).toEqual(["start n1 m1"]);
    expect(app.value(COMPOSER)).toBe("Fix it");
    expect(app.texts()).toEqual(before);
  });

  test("Escape says no", async () => {
    const { calls, answers } = strictHost();
    const { app } = await openWith("Fix it", { answers });

    await app.press(SEND);
    await app.keyboard.press("Escape");

    expect(app.count(QUESTION)).toBe(0);
    expect(calls).toEqual(["start n1 m1"]);
    expect(app.value(COMPOSER)).toBe("Fix it");
  });

  test("a yes that cannot be kept says why", async () => {
    const { answers } = strictHost();
    const full = problem("database", null, "disk is full");
    const { app } = await openWith("Fix it", {
      answers: { ...answers, "Host.trust": async () => full },
    });

    await app.press(SEND);
    await app.press("role:button[Trust and Start]");

    expect(app.texts()).toContain("disk is full");
    expect(app.value(COMPOSER)).toBe("Fix it");
  });

  test("names the repository as soon as EvoMix works with Claude Code", async () => {
    const asked = { ...NOT_TRUSTED, repository: "/private/code/shop" };
    const line =
      "Claude Code applies your answer to the whole Git repository: /private/code/shop";
    // A person can install it later, and the answer counts then.
    for (const agents of [[CODEX], [CODEX, { ...CLAUDE, status: "missing" as const }]]) {
      const { answers } = strictHost(asked);
      const { app } = await openWith("Fix it", {
        answers: { ...answers, "Host.agents": { agents, problem: null } },
      });
      await app.press(SEND);

      expect(app.texts().includes(line)).toBe(agents.length === 2);
    }
  });
});
