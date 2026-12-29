import { ArrowUp, Square } from "lucide";
import { cleanup, effect, signal, View } from "nsh";
import type { InputRef, JSX } from "nsh";
import { Input } from "nsh/base";
import { t } from "nsh/i18n";
import { Button } from "./button";
import { bindFocusKeys } from "./focus";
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
  let input: InputRef | undefined;
  const { clearGuard, stop, submit, stopFocused } = useStopReturnGuard(props, () => input);
  // The button that was pressed loses the focus as it turns off or goes, so the text takes it.
  const send = () => {
    if (!sendable()) return;
    clearGuard();
    props.onSend();
    input?.focus();
  };
  const typing = signal(false);
  const { focused, blurred } = bindFocusKeys(
    () => typing.set(true),
    () => {
      typing.set(false);
      clearGuard();
    },
    clearGuard,
  );
  // `focus-within:` would also mark the box while one of its buttons has the focus and its ring.
  const box = () => {
    const edge = typing() ? "border-ring outline-2 -outline-offset-2 outline-ring" : "border-input";
    const dimmed = props.disabled ? "opacity-60" : "";
    return `rounded-lg border bg-background shadow-xs ${quick} ${edge} ${dimmed}`;
  };
  return (
    <View class={box()} testID="composer-box">
      <Input
        ref={(element) => (input = element)}
        onFocus={focused}
        onBlur={blurred}
        class="max-h-40 min-h-12 px-3 py-2.5 text-sm text-foreground placeholder:text-muted-foreground"
        accessibilityLabel={props.label}
        placeholder={props.placeholder}
        multiline
        submitBehavior="submit"
        value={props.value}
        disabled={props.disabled}
        // nsh 0.11.1 still lets a disabled input be typed in, which `readonly` stops.
        readonly={props.disabled}
        onChange={({ value }) => {
          clearGuard();
          props.onChange(value);
        }}
        onKeyPress={({ key }) => {
          if (key !== "Enter") clearGuard();
        }}
        onMouseUp={clearGuard}
        onSubmit={() => submit(send)}
      />
      <View class="flex-row items-center gap-2 px-2 pb-2">
        {props.leading}
        <View class="flex-1" />
        <If when={props.working}>
          <StopButton
            working={Boolean(props.working)}
            onStop={stop}
            onFocusChange={stopFocused.set}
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

function useStopReturnGuard(props: ComposerProps, input: () => InputRef | undefined) {
  let guard = false;
  const stopFocused = signal(false);
  const clearGuard = () => {
    guard = false;
  };
  const stop = () => {
    stopFocused.set(false);
    props.onStop?.();
    // A stop that is still waiting keeps the Return that activated it from sending the draft.
    guard = Boolean(props.working);
    input()?.focus();
  };
  let wasWorking = Boolean(props.working);
  // A focused Stop goes when the agent finishes; its Return must not send the draft under it.
  effect(() => {
    const working = Boolean(props.working);
    const stopped = wasWorking && !working;
    wasWorking = working;
    if (!stopped || !stopFocused()) return;
    stopFocused.set(false);
    guard = true;
    input()?.focus();
  });
  const submit = (send: () => void) => {
    if (!guard) send();
  };
  cleanup(clearGuard);
  return { clearGuard, stop, submit, stopFocused };
}

function StopButton(props: {
  working: boolean;
  onStop: () => void;
  onFocusChange: (focused: boolean) => void;
}) {
  return (
    <View
      onFocusIn={() => props.onFocusChange(true)}
      onFocusOut={() => {
        // Removal reports the focus leaving after `working` has already turned false.
        if (props.working) props.onFocusChange(false);
      }}
    >
      <Button
        label={t("ui.stop")}
        icon={Square}
        iconOnly
        size="small"
        variant="outline"
        onPress={props.onStop}
      />
    </View>
  );
}
