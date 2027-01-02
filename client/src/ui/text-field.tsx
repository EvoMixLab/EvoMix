import { Text, View } from "nsh";
import type { AutoCapitalize, JSX, KeyboardType } from "nsh";
import { Input } from "nsh/base";
import { t } from "nsh/i18n";
import { bindFocusKeys } from "./focus";
import { quick } from "./motion";
import { Warning } from "./warning";

const CONTROL = `rounded-md border bg-background px-3 text-sm text-foreground placeholder:text-muted-foreground ${quick} focus-visible:outline-2 focus-visible:outline-ring disabled:opacity-60`;

export interface TextFieldProps {
  label: string;
  /** Only screen readers hear the label, because something else beside the field says it. */
  isLabelHidden?: boolean;
  value: string;
  onChange: (value: string) => void;
  /** Return in a field of one line, or with `returnSends`. */
  onSubmit?: () => void;
  /**
   * In several lines, Return hands the text over, and Shift with Return begins a new line. The field
   * begins with one line and grows.
   */
  returnSends?: boolean;
  /** It takes the keyboard focus as soon as it shows. */
  autoFocus?: boolean;
  /** Its whole text is selected when it gets the focus, so that the first key replaces it. */
  selectsOnFocus?: boolean;
  /** In characters. The field takes no more. */
  maxLength?: number;
  placeholder?: string;
  description?: string;
  error?: string | null;
  multiline?: boolean;
  /** Shows dots, on one line even if `multiline` is set, and nothing completes or corrects the text. */
  secret?: boolean;
  disabled?: boolean;
  keyboardType?: KeyboardType;
  autoCapitalize?: AutoCapitalize;
  autoCorrect?: boolean;
  /** What sits beside the input, such as a button. */
  trailing?: JSX.Element;
  /** Layout only. */
  class?: string;
}

export function TextField(props: TextFieldProps) {
  const { focused, blurred } = bindFocusKeys();
  // nsh 0.11.1 shows a masked text of several lines as it is.
  const multiline = () => props.multiline && !props.secret;
  const control = () => {
    const growing = props.returnSends ? "max-h-24 min-h-9 py-2" : "min-h-20 py-2";
    const height = multiline() ? growing : "h-8";
    const edge = props.error ? "border-destructive" : "border-input";
    return `flex-1 ${height} ${edge} ${CONTROL}`;
  };
  // Dots hide that nsh 0.11.1 has put spaces in place of the line breaks in a pasted text.
  const warning = () => (props.secret && props.value.includes(" ") ? t("ui.secretHasSpaces") : null);
  const spoken = () =>
    [props.error, warning(), props.description].filter(Boolean).join(" ") || undefined;
  // A secret is spoken as dots, one for each character, never as the characters.
  const spokenValue = () =>
    props.secret ? { text: "•".repeat(Array.from(props.value).length) } : undefined;
  return (
    <View class={`gap-1.5 ${props.class ?? ""}`}>
      <If when={!props.isLabelHidden}>
        <Text class="text-sm font-medium text-foreground">{props.label}</Text>
      </If>
      <View class="flex-row gap-2">
        <Input
          class={control()}
          onFocus={focused}
          onBlur={blurred}
          accessibilityLabel={props.label}
          accessibilityDescription={spoken()}
          accessibilityState={{ invalid: Boolean(props.error) }}
          accessibilityValue={spokenValue()}
          value={props.value}
          placeholder={props.placeholder}
          autoFocus={props.autoFocus}
          selectTextOnFocus={props.selectsOnFocus}
          maxLength={props.maxLength}
          multiline={multiline()}
          // Return keeps the focus, so that what was sent can be corrected.
          submitBehavior={multiline() && !props.returnSends ? "newline" : "submit"}
          disabled={props.disabled}
          // nsh 0.11.1 still lets a disabled input be typed in, which `readonly` stops.
          readonly={props.disabled}
          keyboardType={props.keyboardType}
          masked={props.secret}
          autoComplete={props.secret ? "off" : undefined}
          autoCapitalize={props.secret ? "none" : props.autoCapitalize}
          autoCorrect={props.secret ? false : props.autoCorrect}
          onChange={({ value }) => props.onChange(value)}
          onSubmit={() => props.onSubmit?.()}
        />
        {props.trailing}
      </View>
      <If when={props.description}>
        <Text class="text-xs text-muted-foreground">{props.description}</Text>
      </If>
      <If when={warning()}>{(message) => <Warning message={message()} />}</If>
      <If when={props.error}>
        <Text role="alert" class="text-sm text-destructive-text">
          {props.error}
        </Text>
      </If>
    </View>
  );
}
