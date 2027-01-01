import { reduceMotion } from "nsh";
import type { ListRef } from "nsh";

/** The share of the view that a page key moves by, as in other views. The rest stays in view. */
const PAGE = 0.875;

/** Goes to the end, without a glide for people who want less motion. */
export const goToEnd = (list?: ListRef) => list?.scrollToEnd({ animated: !reduceMotion() });

/** Moves a list by a page. It does not glide, because a held key would measure it on its way. */
export async function turnPage(list: ListRef | undefined, to: "up" | "down") {
  const [start, view] = await Promise.all([list?.measureScrollPosition(), list?.measure()]);
  if (!start || !view) return;
  const page = PAGE * view.bounds.size.height;
  const viewOffset = (to === "up" ? page : -page) - start.offset;
  list?.scrollToIndex({ index: start.index, viewOffset, animated: false });
  await list?.measure();
  // At its next layout nsh returns to the place of a jump, even from a new end, so ask for one now.
  await list?.measure();
}
