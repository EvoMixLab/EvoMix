import { LoaderCircle } from "lucide";
import type { IconNode } from "lucide";
import { Text } from "nsh";
import type { JSX } from "nsh";
import { Button as BaseButton, Tooltip } from "nsh/base";
import { Icon } from "./icon";
import { appear, gone, quick } from "./motion";

export type ButtonVariant = "primary" | "outline" | "secondary" | "ghost" | "destructive";
export type ButtonSize = "default" | "small";

/** `feedback` is what says that the button can be pressed. */
const BOXES: Record<ButtonVariant, { look: string; feedback: string }> = {
  primary: { look: "border-primary bg-primary", feedback: "hover:opacity-90 active:opacity-80" },
  outline: {
    look: "border-input bg-popover shadow-xs",
    feedback: "hover:bg-accent active:bg-accent",
  },
  secondary: {
    look: "border-transparent bg-secondary",
    feedback: "hover:bg-foreground/10 active:bg-foreground/10",
  },
  ghost: { look: "border-transparent", feedback: "hover:bg-accent active:bg-accent" },
  destructive: {
    look: "border-destructive bg-destructive",
    feedback: "hover:opacity-90 active:opacity-80",
  },
};

const INKS: Record<ButtonVariant, { text: string; tint: string }> = {
  primary: { text: "text-primary-foreground", tint: "tint-primary-foreground" },
  outline: { text: "text-foreground", tint: "tint-foreground" },
  secondary: { text: "text-secondary-foreground", tint: "tint-secondary-foreground" },
  ghost: { text: "text-foreground", tint: "tint-foreground" },
  destructive: { text: "text-destructive-foreground", tint: "tint-destructive-foreground" },
};

const SIZES: Record<ButtonSize, { labelled: string; square: string }> = {
  default: { labelled: "h-8 gap-2 px-3", square: "size-8" },
  small: { labelled: "h-7 gap-1.5 px-2.5", square: "size-7" },
};

const BASE = `max-w-full items-center justify-center rounded-md border ${quick} focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-ring disabled:opacity-60`;
const BUBBLE = `rounded-md border border-border bg-popover px-2 py-1 shadow-lg ${appear}`;

export interface ButtonProps {
  /** What the button says. A button that shows only its icon still says it to screen readers. */
  label: string;
  variant?: ButtonVariant;
  size?: ButtonSize;
  icon?: IconNode;
  /** The icon follows the label, as the arrow of a button that opens a menu does. */
  iconAtEnd?: boolean;
  iconOnly?: boolean;
  /** Shows while the pointer rests on it. Without it, a button with only an icon shows its label. */
  tooltip?: string;
  /** Its action is under way, so a press does nothing. A menu that it triggers still opens. */
  loading?: boolean;
  /** Dim for a while, and a press does nothing. Unlike a disabled one, it keeps the focus. */
  paused?: boolean;
  disabled?: boolean;
  /** Layout only, such as `flex-1`. */
  class?: string;
  onPress?: () => void;
}

export function Button(props: ButtonProps) {
  const ink = () => INKS[props.variant ?? "primary"];
  const box = () => {
    const size = SIZES[props.size ?? "default"];
    const shape = props.iconOnly ? size.square : size.labelled;
    const direction = props.iconAtEnd ? "flex-row-reverse" : "flex-row";
    const { look, feedback } = BOXES[props.variant ?? "primary"];
    // Disabling would drop the keyboard focus, and dimming would fade its ring.
    const resting = props.paused ? "opacity-60" : `${feedback} active:scale-[0.97]`;
    const state = props.loading ? "" : resting;
    return `${direction} ${BASE} ${look} ${state} ${shape} ${props.class ?? ""}`;
  };
  return (
    <BaseButton
      class={box()}
      accessibilityLabel={props.label}
      accessibilityHint={props.tooltip}
      disabled={props.disabled}
      busy={Boolean(props.loading || props.paused)}
      tooltip={hint(props)}
      onPress={() => {
        if (!props.loading && !props.paused) props.onPress?.();
      }}
    >
      <If
        when={props.loading}
        else={
          <If when={props.icon}>
            {(icon) => <Icon icon={icon()} class={`size-4 ${ink().tint}`} />}
          </If>
        }
      >
        <Icon
          icon={LoaderCircle}
          class={`size-4 animate-spin motion-reduce:animate-none ${ink().tint}`}
        />
      </If>
      <If when={!props.iconOnly}>
        <Text class={`shrink truncate text-base font-medium ${ink().text}`}>{props.label}</Text>
      </If>
    </BaseButton>
  );
}

/** The tooltip of a button: its own text, else the label of a button that has only an icon. */
function hint(props: ButtonProps): JSX.Element | undefined {
  const text = props.tooltip ?? (props.iconOnly ? props.label : undefined);
  if (!text) return undefined;
  return (
    <Tooltip class={BUBBLE} startingClass={gone} endingClass={gone}>
      <Text class="text-xs text-foreground">{text}</Text>
    </Tooltip>
  );
}
