import { Check } from "lucide";
import { View } from "nsh";
import type { JSX } from "nsh";
import { Checkbox as BaseCheckbox } from "nsh/base";
import { ChoiceText, spokenDetails } from "./choice";
import type { ChoiceTextProps } from "./choice";
import { Icon } from "./icon";
import { quick } from "./motion";

const ROW =
  "max-w-full flex-row items-start gap-2 self-start rounded-sm focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring disabled:opacity-60";
const BOX = `mt-0.5 size-4 items-center justify-center rounded-[5px] border border-input bg-background ${quick} checked:border-primary checked:bg-primary`;

export interface CheckboxProps extends ChoiceTextProps {
  /** The screen keeps it: a press only asks for a change. */
  checked: boolean;
  onChange: (checked: boolean) => void;
  disabled?: boolean;
  /**
   * Below the explanation, such as a field: a press there does not reach the box, and `disabled` does
   * not reach this.
   */
  children?: JSX.Element;
}

export function Checkbox(props: CheckboxProps) {
  return (
    <View class="gap-1.5">
      <BaseCheckbox
        class={ROW}
        indicatorClass={BOX}
        accessibilityLabel={props.label}
        accessibilityDescription={spokenDetails(props.details)}
        checked={props.checked}
        disabled={props.disabled}
        onChange={({ checked }) => props.onChange(checked)}
        indicator={
          <If when={props.checked}>
            <Icon icon={Check} class="size-3 tint-primary-foreground" />
          </If>
        }
      >
        <ChoiceText label={props.label} details={props.details} />
      </BaseCheckbox>
      <If when={props.children}>
        <View class="pl-6">{props.children}</View>
      </If>
    </View>
  );
}
