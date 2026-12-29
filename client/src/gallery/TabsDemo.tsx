import { signal, Text } from "nsh";
import { t } from "nsh/i18n";
import { Tabs } from "../ui/tabs";
import { Section } from "./Section";

type View = "conversation" | "changes" | "terminal";

export function TabsDemo() {
  const view = signal<View>("conversation");
  const tabs = () =>
    [
      { value: "conversation", label: t("gallery.tabs.conversation") },
      { value: "changes", label: t("gallery.tabs.changes") },
      { value: "terminal", label: t("gallery.tabs.terminal"), disabled: true },
    ] as const;
  const shown = () => tabs().find((tab) => tab.value === view())?.label ?? "";
  return (
    <Section title={t("gallery.tabs.title")}>
      <Tabs
        label={t("gallery.tabs.title")}
        tabs={tabs()}
        value={view()}
        onChange={(next) => view.set(next)}
      />
      <Text class="text-sm text-muted-foreground">
        {t("gallery.tabs.content", { name: shown() })}
      </Text>
    </Section>
  );
}
