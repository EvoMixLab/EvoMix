import { View } from "nsh";
import { t } from "nsh/i18n";
import { Button } from "../ui/button";
import { keysWithin, whenFocusGoes } from "../ui/focus";
import { TextField } from "../ui/text-field";

export interface ReasonFieldProps {
  /** Such as "What should Codex do instead?" */
  label: string;
  /** Says how the agent gets the text. */
  help: string;
  /** What the button that sends it says. */
  send: string;
  value: string;
  /** Whether a press counts. */
  isOn: boolean;
  takesFocus: boolean;
  onChange: (value: string) => void;
  onBack: () => void;
  onSend: () => void;
}

/** Where somebody writes what the agent should do instead. */
export function ReasonField(props: ReasonFieldProps) {
  const focus = whenFocusGoes();
  const keys = keysWithin({ escape: () => props.onBack() });
  return (
    <View class="shrink-0 gap-3 border-t border-border px-4 py-3" {...focus}>
      <View {...keys}>
        <TextField
          label={props.label}
          description={props.help}
          value={props.value}
          onChange={props.onChange}
          multiline
          returnSends
          autoFocus={props.takesFocus}
          onSubmit={props.onSend}
        />
      </View>
      <View class="flex-row flex-wrap items-center justify-between gap-2">
        <Button label={t("panel.back")} variant="ghost" onPress={props.onBack} />
        <Button
          label={props.send}
          disabled={props.value.trim() === ""}
          paused={!props.isOn}
          onPress={props.onSend}
        />
      </View>
    </View>
  );
}
