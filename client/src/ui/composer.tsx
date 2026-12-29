import { ArrowUp, Square } from "lucide";
import { View } from "nsh";
import type { JSX } from "nsh";
import { Input } from "nsh/base";
import { t } from "nsh/i18n";
import { Button } from "./button";
import { quick } from "./motion";

/** While the agent is at work, Stop shows beside Send. */
type Stoppable =
  | { working: boolean; onStop: () => void }
  | { working?: undefined; onStop?: undefined };

export type ComposerProps = Stoppable & ComposerBase;

interface ComposerBase {
  /** What screen readers call the text field. */
  label: string;
  /** The screen keeps the text, so that unsent text survives leaving it. */
  value: string;
  onChange: (value: string) => void;
  /** Return or the Send button, with text in the field. */
  onSend: () => void;
  disabled?: boolean;
  placeholder?: string;
  /** What sits at the start of the row below the text, such as the menu of agents. */
  leading?: JSX.Element;
}

export function Composer(props: ComposerProps) {
  const sendable = () => !props.disabled && props.value.trim() !== "";
  const send = () => {
    if (sendable()) props.onSend();
  };
  const box = () =>
    `rounded-lg border border-input bg-background shadow-xs ${quick} focus-within:border-ring ${props.disabled ? "opacity-60" : ""}`;
  return (
    <View class={box()}>
      <Input
        class="max-h-40 min-h-12 px-3 py-2.5 text-sm text-foreground placeholder:text-muted-foreground"
        accessibilityLabel={props.label}
        placeholder={props.placeholder}
        multiline
        submitBehavior="submit"
        value={props.value}
        disabled={props.disabled}
        // nsh 0.11.1 still lets a disabled input be typed in, which `readonly` stops.
        readonly={props.disabled}
        onChange={({ value }) => props.onChange(value)}
        onSubmit={send}
      />
      <View class="flex-row items-center gap-2 px-2 pb-2">
        {props.leading}
        <View class="flex-1" />
        <If when={props.working}>
          <Button
            label={t("ui.stop")}
            icon={Square}
            iconOnly
            size="small"
            variant="outline"
            onPress={() => props.onStop?.()}
          />
        </If>
        <Button
          label={t("ui.send")}
          icon={ArrowUp}
          iconOnly
          size="small"
          disabled={!sendable()}
          onPress={send}
        />
      </View>
    </View>
  );
}
