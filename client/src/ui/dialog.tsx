import { Scroll, signal, Text, View } from "nsh";
import type { JSX } from "nsh";
import { Dialog as BaseDialog } from "nsh/base";

const CARD =
  "m-auto max-h-[90%] w-full max-w-md gap-4 rounded-xl border border-border bg-popover p-6 shadow-2xl";

export interface DialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  title: string;
  description?: string;
  /** The buttons, the one that confirms last. */
  actions: JSX.Element;
  /** While what the dialog has started goes on, nobody can close it. */
  busy?: boolean;
  children?: JSX.Element;
}

/** For a question with a yes or no and nothing else, use `AlertDialog` of `nsh/base`. */
export function Dialog(props: DialogProps) {
  const room = signal(0);
  const content = signal(0);
  // A focusable scroll view takes the first focus, so it is one only while it has something to scroll.
  const overflows = () => content() > room() + 1;
  return (
    <BaseDialog
      open={props.open}
      animation="fade"
      accessibilityLabel={props.title}
      accessibilityDescription={props.description}
      backdropClass="bg-scrim"
      class={CARD}
      closeOnEscape={!props.busy}
      closeOnBackdropPress={!props.busy}
      onOpenChange={({ open }) => props.onOpenChange(open)}
    >
      {/* What is taller than the window scrolls, so that the buttons stay in it. */}
      <Scroll
        class="shrink focus-visible:outline-2 focus-visible:outline-ring"
        focusable={overflows()}
        onLayout={({ bounds }) => room.set(bounds.size.height)}
      >
        <View class="gap-4" onLayout={({ bounds }) => content.set(bounds.size.height)}>
          <View class="gap-1">
            <Text class="text-lg font-semibold text-foreground">{props.title}</Text>
            <If when={props.description}>
              <Text class="text-sm text-muted-foreground">{props.description}</Text>
            </If>
          </View>
          {props.children}
        </View>
      </Scroll>
      <View class="flex-row flex-wrap justify-end gap-2">{props.actions}</View>
    </BaseDialog>
  );
}
