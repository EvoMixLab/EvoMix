import { View } from "nsh";
import type { JSX } from "nsh";
import { Radio, RadioGroup as BaseRadioGroup } from "nsh/base";
import { ChoiceText, spokenDetails } from "./choice";
import type { ChoiceTextProps } from "./choice";
import { quick } from "./motion";

const ROW =
  "group max-w-full flex-row items-start gap-2 self-start rounded-sm focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring disabled:opacity-60";
const CIRCLE = `mt-0.5 size-4 items-center justify-center rounded-full border border-input bg-background ${quick} group-checked:border-primary`;

export interface RadioOption extends ChoiceTextProps {
  /** Different for each option. An agent can offer the same label twice. */
  value: string;
  /**
   * Below the option, such as a preview or a field: a press there does not reach the option, and
   * `disabled` does not reach this.
   */
  content?: JSX.Element;
}

export interface RadioGroupProps {
  /** What the question is, for screen readers. */
  label: string;
  options: readonly RadioOption[];
  /** `null` while nothing is chosen. */
  value: string | null;
  onChange: (value: string) => void;
  disabled?: boolean;
}

export function RadioGroup(props: RadioGroupProps) {
  return (
    <BaseRadioGroup accessibilityLabel={props.label} axis="vertical" class="gap-2">
      <Each of={props.options} key={(option) => option.value}>
        {(option) => (
          <View class="gap-1.5">
            <Radio
              class={ROW}
              accessibilityLabel={option().label}
              accessibilityDescription={spokenDetails(option().details)}
              checked={option().value === props.value}
              disabled={props.disabled}
              onChange={() => props.onChange(option().value)}
            >
              <View class={CIRCLE}>
                <View class="size-2 rounded-full group-checked:bg-primary" />
              </View>
              <ChoiceText label={option().label} details={option().details} />
            </Radio>
            <If when={option().content}>
              <View class="pl-6">{option().content}</View>
            </If>
          </View>
        )}
      </Each>
    </BaseRadioGroup>
  );
}
