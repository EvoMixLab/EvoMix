import type { ListRef } from "nsh";

/** The share of the view that a page key moves by, as in other views. The rest stays in view. */
export const PAGE = 0.875;

/** How many pages up were asked for and not turned yet. Pages down count below zero. */
let waiting = 0;

/** Goes to the end. It does not glide, because nsh forgets the end when a row comes on the way. */
export function goToEnd(list?: ListRef) {
  waiting = 0;
  list?.scrollToEnd({ animated: false });
}

/** Moves a list by a page. It does not glide, because a held key would measure it on its way. */
export async function turnPage(list: ListRef | undefined, to: "up" | "down") {
  waiting += to === "up" ? 1 : -1;
  const [start, view] = await Promise.all([list?.measureScrollPosition(), list?.measure()]);
  // Presses that had to wait together measure the same place, so the first one turns all pages.
  const pages = waiting;
  waiting = 0;
  if (!start || !view || pages === 0) return;
  const viewOffset = pages * PAGE * view.bounds.size.height - start.offset;
  list?.scrollToIndex({ index: start.index, viewOffset, animated: false });
  await list?.measure();
  // At its next layout nsh returns to the place of a jump, even from a new end, so ask for one now.
  await list?.measure();
}
