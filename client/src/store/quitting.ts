import { signal, untracked } from "nsh";
import type { Accessor } from "nsh";
import { Application } from "nsh/desktop";
import { Host } from "evomix-native";
import type { Problem } from "evomix-native";
import { storeDrafts } from "./drafts";
import { mistake } from "./mistake";
import { isAtWork, sessions } from "./sessions";
import { showWindow, windowClosed } from "./window";

/** What gets lost if EvoMix quits. */
export type Loss =
  /** So many agents were at work when somebody wanted to quit. */
  | { of: "work"; agents: number }
  /** There is no room for text that was not sent. */
  | { of: "text" }
  /** The host has failed, and nothing works any more. */
  | { of: "host"; problem: Problem };

/** Whether to quit all the same. */
export interface Question {
  loss: Loss;
  /** The answer was yes, and EvoMix is about to quit. */
  isLeaving: boolean;
}

const question = signal<Question | null>(null);
export const quitQuestion: Accessor<Question | null> = question;

/** EvoMix quits without a question. */
let isQuitting = false;

/** nsh gives an app that quits only 200 ms, so everything happens before. */
export function listenForQuitting() {
  Application.setQuitRequestOptions({ system: true });
  Application.on("quitRequest", () => {
    if (isQuitting) return;
    // The person can have closed the window with the question.
    if (untracked(question)) return showWindow();
    const agents = untracked(sessions).filter(({ state }) => isAtWork(state)).length;
    if (agents > 0) return ask({ of: "work", agents });
    isQuitting = true;
    windowClosed();
    void storeText();
  });
}

/** Opens the window again, unless what the person writes there could be lost. */
export function reopenWindow() {
  if (!isQuitting) showWindow();
}

export function answerQuitting(isYes: boolean) {
  const asked = untracked(question);
  if (!asked) return;
  if (!isYes) {
    question.set(null);
    Application.cancelQuitRequest();
    return;
  }
  question.set({ ...asked, isLeaving: true });
  if (asked.loss.of === "work") void storeText();
  else if (asked.loss.of === "text") void closeSessions();
  else Application.quit();
}

function ask(loss: Loss) {
  isQuitting = false;
  question.set({ loss, isLeaving: false });
  showWindow();
}

async function storeText() {
  if (await storeDrafts()) await closeSessions();
  else ask({ of: "text" });
}

async function closeSessions() {
  const problem = await Host.close().catch(mistake);
  if (problem) ask({ of: "host", problem });
  else Application.quit();
}
