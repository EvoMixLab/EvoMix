import { ArrowUp, Square } from "lucide";
import { cleanup, computed, effect, keymap, signal, View } from "nsh";
import type { InputRef, JSX, PasteEvent } from "nsh";
import { Input } from "nsh/base";
import { t } from "nsh/i18n";
import { Button } from "./button";
import { Above, DropHint } from "./composer-parts";
import { bindFocusKeys } from "./focus";
import { quick } from "./motion";

/** The host takes no larger file without a path of its own, so nsh does not read more bytes. */
const LARGEST_PASTE = 50_000_000;
/** How high the text field is at least and at most, for two and for seven lines. */
const LEAST_TEXT = 48;
const MOST_TEXT = 160;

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
  /** Return or the Send button, with text in the field or with `hasMore`. */
  onSend: () => void;
  disabled?: boolean;
  /** Off while nothing can be sent, such as before a folder is chosen. The text stays editable. */
  canSend?: boolean;
  /** The agent is stopping: Stop shows that it is at work, and nothing can be sent. */
  stopping?: boolean;
  /** The tooltip of Stop. Without it, Stop shows its label. */
  stopHint?: string;
  placeholder?: string;
  /** The text field takes the keyboard focus as soon as it shows. */
  autoFocus?: boolean;
  /** Gets the text field, for a screen that gives it the focus later. */
  inputRef?: (input: InputRef) => void;
  /** What sits at the start of the row below the text, such as the menu of agents. */
  leading?: JSX.Element;
  /**
   * What goes with the text, above it, such as attachments. If there is nothing, the screen leaves
   * it out. The text then gets the focus, if something in here had it.
   */
  above?: JSX.Element;
  /** Something can be sent besides the text. */
  hasMore?: boolean;
  /** Gets Page Up and Page Down from the text field. Without it, they move the text. */
  onPage?: (to: "up" | "down") => void;
  /** The room that the screen has to spare, or lacks if it is negative. A long text scrolls then. */
  spare?: number;
  /** Gets what is pasted, and returns the text to insert. Without it, a paste inserts its text. */
  onPaste?: (pasted: PasteEvent) => string;
  /** Covers the box while something is dragged over the screen. */
  dropHint?: string;
}

export function Composer(props: ComposerProps) {
  let input: InputRef | undefined;
  const actions = useComposerActions(props, () => input);
  // Each look at the property would build all of it again.
  const above = computed(() => props.above);
  const height = signal(0);
  // nsh reports both from the same layout. What the text gives away is spare, so their sum stays.
  const most = () =>
    props.spare === undefined || height() === 0
      ? MOST_TEXT
      : Math.min(MOST_TEXT, Math.max(LEAST_TEXT, height() + props.spare));
  // `focus-within:` would also mark the box while one of its buttons has the focus and its ring.
  const box = () => {
    const edge = actions.typing()
      ? "border-ring outline-2 -outline-offset-2 outline-ring"
      : "border-input";
    const dimmed = props.disabled ? "opacity-60" : "";
    return `rounded-lg border bg-background shadow-xs ${quick} ${edge} ${dimmed}`;
  };
  return (
    <View
      class={box()}
      testID="composer-box"
      focusable={false}
      accessible={false}
      onPress={actions.clearGuard}
    >
      <If when={above()}>
        <Above onFocusLost={() => input?.focus()}>{above()}</Above>
      </If>
      <Input
        ref={(element) => {
          input = element;
          props.inputRef?.(element);
        }}
        onFocus={actions.focused}
        onBlur={actions.blurred}
        onCompositionChange={actions.compositionChange}
        class="px-3 py-2.5 text-sm text-foreground placeholder:text-muted-foreground"
        style={{ minHeight: LEAST_TEXT, maxHeight: most() }}
        onLayout={({ bounds }) => height.set(bounds.size.height)}
        accessibilityLabel={props.label}
        placeholder={props.placeholder}
        autoFocus={props.autoFocus}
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
        pasteBehavior={props.onPaste ? "report" : "insert"}
        pasteMaxSize={LARGEST_PASTE}
        onPaste={actions.paste}
      />
      <View class="flex-row items-center gap-2 px-2 pb-2">
        {props.leading}
        <View class="flex-1" />
        <If when={props.working}>
          <StopButton
            working={Boolean(props.working)}
            stopping={Boolean(props.stopping)}
            hint={props.stopHint}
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
      <If when={props.dropHint}>{(hint) => <DropHint text={hint()} />}</If>
    </View>
  );
}

interface ReturnState {
  focused: boolean;
  composing: boolean;
  skipReturn: boolean;
  remove?: () => void;
}

function bindReturn(state: ReturnState, submit: () => void) {
  state.remove?.();
  // The default repeat policy consumes a held Return's auto-repeats.
  state.remove = keymap.bind("enter", submit, {
    forFocus: true,
    overFocused: true,
    when: "always",
  });
}

function endReturn(state: ReturnState) {
  state.remove?.();
  state.remove = undefined;
}

function useComposerReturn(send: () => void, onPage: ComposerProps["onPage"]) {
  const state: ReturnState = { focused: false, composing: false, skipReturn: false };
  const clearGuard = () => {
    state.skipReturn = false;
  };
  const protect = () => {
    state.skipReturn = true;
  };
  const submit = () => {
    if (state.composing) return;
    if (state.skipReturn) {
      clearGuard();
      return;
    }
    send();
  };
  const controls = useReturnKeys(state, submit, clearGuard, onPage);
  return { clearGuard, protect, submit, ...controls };
}

function useReturnKeys(
  state: ReturnState,
  submit: () => void,
  clearGuard: () => void,
  onPage: ComposerProps["onPage"],
) {
  const typing = signal(false);
  const bind = () => bindReturn(state, submit);
  const { focused, blurred } = bindFocusKeys(
    () => {
      state.focused = true;
      typing.set(true);
      if (!state.composing) bind();
    },
    () => {
      state.focused = false;
      typing.set(false);
      clearGuard();
      endReturn(state);
    },
    clearGuard,
    onPage,
  );
  const compositionChange = (event: { composing: boolean; text: string }) => {
    state.composing = event.composing;
    if (state.composing) endReturn(state);
    else if (state.focused) bind();
  };
  cleanup(() => {
    clearGuard();
    endReturn(state);
  });
  return { typing, focused, blurred, compositionChange };
}

function useComposerActions(props: ComposerProps, input: () => InputRef | undefined) {
  const sendable = () =>
    !props.disabled &&
    props.canSend !== false &&
    !props.stopping &&
    (Boolean(props.hasMore) || props.value.trim() !== "");
  const send = () => {
    if (!sendable()) return;
    props.onSend();
    input()?.focus();
  };
  const controls = useComposerReturn(send, props.onPage);
  const { stop, onStopFocusChange } = useStopReturn(props, input, controls.protect);
  const sendAndClear = () => {
    controls.clearGuard();
    send();
  };
  const paste = (pasted: PasteEvent) => {
    // nsh 0.11.1 still tells a disabled input that has the focus.
    if (props.disabled) return;
    const text = props.onPaste?.(pasted);
    if (text) input()?.insertText(text);
  };
  return { ...controls, sendable, send: sendAndClear, paste, stop, onStopFocusChange };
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
    stopFocused = false;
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
    } else if (stopped && stopFocused) {
      protect();
      input()?.focus();
    }
  });
  return { stop, onStopFocusChange };
}

function StopButton(props: {
  working: boolean;
  stopping: boolean;
  hint?: string;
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
        loading={props.stopping}
        tooltip={props.hint}
        onPress={props.onStop}
      />
    </View>
  );
}
