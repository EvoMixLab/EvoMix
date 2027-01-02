import { ChevronDown } from "lucide";
import { Scroll, signal, untracked, View } from "nsh";
import type { JSX, ScrollRef } from "nsh";
import { t } from "nsh/i18n";
import { Button } from "./button";
import { whenFocusGoes } from "./focus";
import { PAGE } from "./scroll";

/** Moves what is scrolled by a page, or back to its start. */
export type TurnPage = (to: "start" | "up" | "down") => void;

export interface ScrolledProps {
  children: JSX.Element;
  /** Such as a line above it. */
  class?: string;
  contentClass?: string;
  /** How much it gives away, compared with what stands beside it, when there is too little room. */
  shrink: number;
  /** So much of the content always has room, if it is that high. */
  least?: number;
  /** Gets the way to scroll it from outside, such as with a key. */
  turnRef?: (turn: TurnPage) => void;
}

/** Is as high as its content, or scrolls. A button below it says when something is out of view. */
export function Scrolled(props: ScrolledProps) {
  let view: ScrollRef | undefined;
  const room = signal(0);
  const offset = signal(0);
  const content = signal(0);
  const size = signal(0);
  const isMoreBelow = () => {
    // Without the button there is more room, so what fits then needs none.
    const fits = content() <= room() + 1;
    return !fits && content() - size() - offset() > 1;
  };
  const turn: TurnPage = (to) => {
    const way = to === "down" ? PAGE : -PAGE;
    const end = Math.max(0, content() - size());
    const top = to === "start" ? 0 : Math.min(end, Math.max(0, offset() + way * size()));
    view?.scrollTo({ y: top, animated: false });
  };
  // An effect that turns a page must not run again when somebody scrolls.
  props.turnRef?.((to) => untracked(() => turn(to)));
  return (
    <View
      class={`overflow-hidden ${props.class ?? ""}`}
      style={{ flexShrink: props.shrink, minHeight: Math.min(content(), props.least ?? 0) }}
      onLayout={({ bounds }) => room.set(bounds.size.height)}
    >
      <Scroll
        ref={(node) => (view = node)}
        class="min-h-0 shrink"
        onLayout={({ bounds }) => size.set(bounds.size.height)}
        onScroll={(place) => offset.set(place.offset.y)}
      >
        <View
          class={props.contentClass}
          onLayout={({ bounds }) => content.set(bounds.size.height)}
        >
          {props.children}
        </View>
      </Scroll>
      <If when={isMoreBelow()}>
        <MoreBelow onPress={() => turn("down")} />
      </If>
    </View>
  );
}

function MoreBelow(props: { onPress: () => void }) {
  const focus = whenFocusGoes();
  return (
    <View class="flex-row justify-center border-t border-border py-0.5" {...focus}>
      <Button
        label={t("ui.moreBelow")}
        icon={ChevronDown}
        variant="ghost"
        size="small"
        onPress={props.onPress}
      />
    </View>
  );
}
