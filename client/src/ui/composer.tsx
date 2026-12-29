import { ArrowUp, Square } from "lucide";
import { cleanup, effect, keymap, signal, View } from "nsh";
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
  let input: InputRef | undefined;
  const actions = useComposerActions(props, () => input);
  // `focus-within:` would also mark the box while one of its buttons has the focus and its ring.
  const box = () => {
    const edge = actions.typing()
      ? "border-ring outline-2 -outline-offset-2 outline-ring"
      : "border-input";
    const dimmed = props.disabled ? "opacity-60" : "";
    return `rounded-lg border bg-background shadow-xs ${quick} ${edge} ${dimmed}`;
  };
  return (
    <View class={box()} testID="composer-box" focusable={false} onPress={actions.clearGuard}>
      <Input
        ref={(element) => (input = element)}
        onFocus={actions.focused}
        onBlur={actions.blurred}
        onCompositionChange={actions.compositionChange}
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
          actions.clearGuard();
          props.onChange(value);
        }}
        onKeyPress={({ key }) => {
          if (key !== "Enter") actions.clearGuard();
        }}
        onPressUp={actions.clearGuard}
        onSubmit={actions.submit}
      />
      <View class="flex-row items-center gap-2 px-2 pb-2">
        {props.leading}
        <View class="flex-1" />
        <If when={props.working}>
          <StopButton
            working={Boolean(props.working)}
            onStop={actions.stop}
            onFocusChange={actions.onStopFocusChange}
          />
        </If>
        <Button
          label={t("ui.send")}
          icon={ArrowUp}
          iconOnly
          size="small"
          disabled={!actions.sendable()}
          onPress={actions.send}
        />
      </View>
    </View>
  );
}

function useComposerActions(props: ComposerProps, input: () => InputRef | undefined) {
  const typing = signal(false);
  let focused = false;
  let composing = false;
  let skipReturn = false;
  let removeReturn: (() => void) | undefined;
  const sendable = () => !props.disabled && props.value.trim() !== "";
  const clearGuard = () => {
    skipReturn = false;
  };
  const send = () => {
    if (!sendable()) return;
    clearGuard();
    props.onSend();
    input()?.focus();
  };
  const submit = () => {
    if (composing) return;
    if (skipReturn) {
      skipReturn = false;
      return;
    }
    send();
  };
  const bindReturn = () => {
    removeReturn?.();
    // The default repeat policy consumes a held Return's auto-repeats.
    removeReturn = keymap.bind("enter", submit, {
      forFocus: true,
      overFocused: true,
      when: "always",
    });
  };
  const { focused: takeFocus, blurred: leaveFocus } = bindFocusKeys(
    () => {
      focused = true;
      typing.set(true);
      if (!composing) bindReturn();
    },
    () => {
      focused = false;
      typing.set(false);
      clearGuard();
      removeReturn?.();
      removeReturn = undefined;
    },
    clearGuard,
  );
  const compositionChange = (event: { composing: boolean; text: string }) => {
    composing = event.composing;
    if (composing) {
      removeReturn?.();
      removeReturn = undefined;
    } else if (focused) bindReturn();
  };
  const { stop, onStopFocusChange } = useStopReturn(props, input, () => {
    skipReturn = true;
  });
  cleanup(() => {
    clearGuard();
    removeReturn?.();
  });
  return {
    typing,
    sendable,
    clearGuard,
    send,
    submit,
    stop,
    focused: takeFocus,
    blurred: leaveFocus,
    compositionChange,
    onStopFocusChange,
  };
}

function useStopReturn(
  props: ComposerProps,
  input: () => InputRef | undefined,
  protect: () => void,
) {
  let stopFocused = false;
  let stopPressed = false;
  let wasWorking = Boolean(props.working);
  const stop = () => {
    if (stopPressed) protect();
    stopPressed = true;
    props.onStop?.();
    input()?.focus();
  };
  const onStopFocusChange = (focused: boolean) => {
    stopFocused = focused;
  };
  effect(() => {
    const working = Boolean(props.working);
    const stopped = wasWorking && !working;
    const started = !wasWorking && working;
    wasWorking = working;
    if (started) {
      stopFocused = false;
      stopPressed = false;
    } else if (stopped && stopFocused && !stopPressed) {
      protect();
      input()?.focus();
    }
  });
  return { stop, onStopFocusChange };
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
