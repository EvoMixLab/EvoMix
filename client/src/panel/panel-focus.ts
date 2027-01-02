import { cleanup, untracked } from "nsh";
import type { ViewRef } from "nsh";
import { isCovered } from "../store/requests";
import type { OpenRequests } from "../store/requests";
import { FocusHome, onceUncovered } from "../ui/focus";
import type { Home } from "../ui/focus";

/** Moves the keyboard focus on from a request: to the one on the screen, or else to the composer. */
export interface PanelFocus extends Home {
  toComposer: () => void;
  /** A request that shows calls it once, and gives its title to what comes back. */
  titleOf: (number: number) => (title: ViewRef) => void;
}

export function usePanelFocus(requests: OpenRequests, isBehindPicture: () => boolean): PanelFocus {
  const composer = FocusHome();
  const isLent = () => isBehindPicture() || isCovered();
  const soon = onceUncovered(isLent);
  const titles = new Map<number, ViewRef>();
  const focusTitle = () => {
    const shown = untracked(() => requests.shown());
    const title = shown && titles.get(shown.number);
    if (title) title.focus();
    else composer.passOn();
  };
  return {
    isLent,
    passOn: () => soon(focusTitle),
    toComposer: () => soon(composer.passOn),
    titleOf: (number) => {
      cleanup(() => titles.delete(number));
      return (title) => titles.set(number, title);
    },
  };
}
