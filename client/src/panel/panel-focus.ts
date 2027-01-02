import { cleanup, effect, signal, untracked } from "nsh";
import type { ViewRef } from "nsh";
import { isCovered } from "../store/requests";
import type { OpenRequests } from "../store/requests";
import { FocusHome } from "../ui/focus";

/** Moves the keyboard focus on from a request. */
export interface PanelFocus {
  /** Whether a dialog in front of the request has the focus, and gives it back when it goes. */
  isLent: () => boolean;
  /** To the request on the screen, or to the composer if there is none. */
  passOn: () => void;
  toComposer: () => void;
  /** A request that shows calls it once, and gives its title to what comes back. */
  titleOf: (number: number) => (title: ViewRef) => void;
}

/** Nothing behind a dialog gets the focus. What should get it waits until the dialog is gone. */
export function usePanelFocus(requests: OpenRequests, isBehindPicture: () => boolean): PanelFocus {
  const focusComposer = FocusHome();
  const isLent = () => isBehindPicture() || isCovered();
  const titles = new Map<number, ViewRef>();
  const goal = signal<"request" | "composer" | null>(null);
  // The next request shows after the one before has gone.
  const go = (to: "request" | "composer") => queueMicrotask(() => goal.set(to));
  effect(() => {
    const to = goal();
    if (to === null || isLent()) return;
    queueMicrotask(() => {
      // A newer goal comes in a moment.
      if (untracked(goal) !== to) return;
      goal.set(null);
      const shown = to === "request" ? untracked(() => requests.shown()) : undefined;
      const title = shown && titles.get(shown.number);
      if (title) title.focus();
      else focusComposer();
    });
  });
  return {
    isLent,
    passOn: () => go("request"),
    toComposer: () => go("composer"),
    titleOf: (number) => {
      cleanup(() => titles.delete(number));
      return (title) => titles.set(number, title);
    },
  };
}
