import { Text, View } from "nsh";
import type { JSX } from "nsh";
import { Dialog as BaseDialog } from "nsh/base";

const CARD =
  "m-auto w-full max-w-md gap-4 rounded-xl border border-border bg-popover p-6 shadow-2xl";

export interface DialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  title: string;
  description?: string;
  /** The buttons, the one that confirms last. */
  actions: JSX.Element;
  children?: JSX.Element;
}

/** For a question with a yes or no and nothing else, use `AlertDialog` of `nsh/base`. */
export function Dialog(props: DialogProps) {
  return (
    <BaseDialog
      open={props.open}
      animation="fade"
      accessibilityLabel={props.title}
      accessibilityDescription={props.description}
      backdropClass="bg-scrim"
      class={CARD}
      onOpenChange={({ open }) => props.onOpenChange(open)}
    >
      <View class="gap-1">
        <Text class="text-lg font-semibold text-foreground">{props.title}</Text>
        <If when={props.description}>
          <Text class="text-sm text-muted-foreground">{props.description}</Text>
        </If>
      </View>
      {props.children}
      <View class="flex-row justify-end gap-2">{props.actions}</View>
    </BaseDialog>
  );
}
