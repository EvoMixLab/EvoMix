import { signal } from "nsh";
import type { Accessor } from "nsh";
import { Window } from "nsh/desktop";

const isOpen = signal(true);

/** The agents go on when a person closes the window. */
export const isWindowOpen: Accessor<boolean> = isOpen;

/** The person has closed the window. */
export function windowClosed() {
  isOpen.set(false);
}

/** Opens the window, or brings it to the front. */
export function showWindow() {
  isOpen.set(true);
  Window.get("main")?.focus();
}
