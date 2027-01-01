import { ShellTerminal } from "evomix-native";
import { signal, View } from "nsh";
import { t } from "nsh/i18n";
import { Button } from "../ui/button";
import { Section } from "./Section";

/** A terminal with the shell of this computer, to try programs such as vim, less and htop. */
export function Terminals() {
  const open = signal(false);
  return (
    <Section title={t("gallery.terminal.title")}>
      <View class="items-start">
        <Button
          label={open() ? t("gallery.terminal.end") : t("gallery.terminal.start")}
          variant="outline"
          onPress={() => open.set(!open())}
        />
      </View>
      <If when={open()}>
        <View testID="terminal" class="h-[360px] w-full rounded-lg border border-border">
          <ShellTerminal label={t("gallery.terminal.label")} />
        </View>
      </If>
    </Section>
  );
}
