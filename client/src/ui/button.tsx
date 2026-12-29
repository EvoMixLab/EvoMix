import { LoaderCircle } from "lucide";
import type { IconNode } from "lucide";
import { Text } from "nsh";
import { Button as BaseButton } from "nsh/base";
import { Icon } from "./icon";
import { quick } from "./motion";

export type ButtonVariant = "primary" | "outline" | "secondary" | "ghost" | "destructive";
export type ButtonSize = "default" | "small";

const BOXES: Record<ButtonVariant, string> = {
  primary: "border-primary bg-primary hover:opacity-90 active:opacity-80",
  outline: "border-input bg-popover shadow-xs hover:bg-accent active:bg-accent",
  secondary: "border-transparent bg-secondary hover:opacity-90 active:opacity-80",
  ghost: "border-transparent hover:bg-accent active:bg-accent",
  destructive: "border-destructive bg-destructive hover:opacity-90 active:opacity-80",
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

const BASE = `items-center justify-center rounded-md border ${quick} active:scale-[0.97] focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-ring disabled:opacity-60`;

export interface ButtonProps {
  /** What the button says. A button that shows only its icon still says it to screen readers. */
  label: string;
  variant?: ButtonVariant;
  size?: ButtonSize;
  icon?: IconNode;
  /** The icon follows the label, as the arrow of a button that opens a menu does. */
  iconAtEnd?: boolean;
  iconOnly?: boolean;
  loading?: boolean;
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
    return `${direction} ${BASE} ${shape} ${BOXES[props.variant ?? "primary"]} ${props.class ?? ""}`;
  };
  return (
    <BaseButton
      class={box()}
      accessibilityLabel={props.label}
      disabled={Boolean(props.disabled || props.loading)}
      busy={Boolean(props.loading)}
      onPress={() => props.onPress?.()}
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
        <Text class={`text-base font-medium ${ink().text}`}>{props.label}</Text>
      </If>
    </BaseButton>
  );
}
