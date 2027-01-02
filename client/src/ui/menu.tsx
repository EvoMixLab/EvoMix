import { Check } from "lucide";
import type { IconNode } from "lucide";
import { computed, linkedSignal, Text } from "nsh";
import type { JSX } from "nsh";
import {
  Menu as BaseMenu,
  MenuItem as BaseMenuItem,
  MenuSeparator as BaseMenuSeparator,
} from "nsh/base";
import { Icon } from "./icon";
import { appear, gone, quick } from "./motion";

const POPUP = `min-w-44 rounded-lg border border-border bg-popover p-1 shadow-lg ${appear}`;
const ITEM = `flex-row items-center gap-2 rounded-sm px-2 py-1.5 ${quick} hover:bg-accent focus:bg-accent active:bg-accent focus-visible:outline-2 focus-visible:outline-ring disabled:opacity-60`;

export interface MenuProps {
  /** What opens the menu, usually a `Button`. */
  trigger: JSX.Element;
  children: JSX.Element;
  /** For a while, a press on the trigger does nothing. */
  paused?: boolean;
  onOpen?: () => void;
}

export function Menu(props: MenuProps) {
  const isPaused = computed(() => Boolean(props.paused));
  // It stays closed after a pause, so it takes no keys from somebody who writes elsewhere.
  const isOpen = linkedSignal(() => {
    isPaused();
    return false;
  });
  return (
    <BaseMenu
      trigger={props.trigger}
      open={isOpen()}
      // Its `onOpen` does not come when somebody opens the menu again while it fades out.
      onOpenChange={({ open }) => {
        const opens = open && !isPaused();
        isOpen.set(opens);
        if (opens) props.onOpen?.();
      }}
      offset={4}
      popupClass={POPUP}
      popupStartingClass={gone}
      popupEndingClass={gone}
    >
      {props.children}
    </BaseMenu>
  );
}

export interface MenuItemProps {
  label: string;
  icon?: IconNode;
  /** Set for one choice of a group, and leave out for an action. */
  checked?: boolean;
  destructive?: boolean;
  disabled?: boolean;
  onSelect?: () => void;
}

export function MenuItem(props: MenuItemProps) {
  const choice = () => props.checked !== undefined;
  const text = () => (props.destructive ? "text-destructive-text" : "text-foreground");
  const tint = () => (props.destructive ? "tint-destructive-text" : "tint-muted-foreground");
  return (
    <BaseMenuItem
      class={ITEM}
      accessibilityLabel={props.label}
      role={choice() ? "menuitemradio" : "menuitem"}
      checked={props.checked ?? null}
      destructive={props.destructive}
      disabled={props.disabled}
      indicatorClass={choice() ? "size-4 opacity-0 checked:opacity-100" : null}
      indicator={choice() ? <Icon icon={Check} /> : undefined}
      onSelect={() => props.onSelect?.()}
    >
      <If when={props.icon}>{(icon) => <Icon icon={icon()} class={`size-4 ${tint()}`} />}</If>
      <Text class={`flex-1 text-sm ${text()}`}>{props.label}</Text>
    </BaseMenuItem>
  );
}

export function MenuSeparator() {
  return <BaseMenuSeparator class="my-1 h-px bg-border" />;
}
