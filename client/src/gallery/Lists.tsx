import { Circle, CircleCheck, CircleHelp, CircleX, ListChecks } from "lucide";
import { signal, View } from "nsh";
import { t } from "nsh/i18n";
import { List } from "../ui/list";
import type { ListItem } from "../ui/list";
import { Section } from "./Section";

function sessions(): ListItem[] {
  return [
    {
      id: "login",
      title: t("gallery.lists.login"),
      detail: t("gallery.lists.working"),
      busy: true,
    },
    {
      id: "dark",
      title: t("gallery.lists.darkMode"),
      detail: t("gallery.lists.waiting"),
      icon: CircleHelp,
      tone: "warning",
    },
    {
      id: "readme",
      title: t("gallery.lists.readme"),
      detail: t("gallery.lists.finished"),
      icon: CircleCheck,
      tone: "success",
      trailing: t("gallery.lists.ago"),
    },
    {
      id: "upgrade",
      title: t("gallery.lists.upgrade"),
      detail: t("gallery.lists.failed"),
      icon: CircleX,
      tone: "destructive",
    },
    {
      id: "plan",
      title: t("gallery.lists.plan"),
      detail: t("gallery.lists.planReady"),
      icon: ListChecks,
      tone: "info",
    },
    {
      id: "docs",
      title: t("gallery.lists.docs"),
      detail: t("gallery.lists.notStarted"),
      icon: Circle,
    },
    {
      id: "old",
      title: t("gallery.lists.old"),
      detail: t("gallery.lists.archived"),
      disabled: true,
    },
  ];
}

export function Lists() {
  const selected = signal<string | null>("login");
  return (
    <Section title={t("gallery.lists.title")}>
      <View class="flex-row flex-wrap gap-3">
        <View testID="gallery-list" class="w-72">
          <List
            class="h-96 rounded-lg border border-sidebar-border bg-sidebar"
            label={t("gallery.lists.title")}
            items={sessions()}
            selected={selected()}
            onSelect={(id) => selected.set(id)}
            empty={t("gallery.lists.empty")}
          />
        </View>
        <View class="w-72">
          <List
            class="h-24 rounded-lg border border-border"
            label={t("gallery.lists.emptyLabel")}
            items={[]}
            selected={null}
            onSelect={() => {}}
            empty={t("gallery.lists.empty")}
          />
        </View>
      </View>
    </Section>
  );
}
