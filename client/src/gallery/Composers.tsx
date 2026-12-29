import { ChevronDown } from "lucide";
import { signal, View } from "nsh";
import { t } from "nsh/i18n";
import { Button } from "../ui/button";
import { Composer } from "../ui/composer";
import { Menu, MenuItem } from "../ui/menu";
import { Section } from "./Section";

export function Composers(props: { onChoose: (name: string) => void }) {
  const draft = signal("");
  const queued = signal("");
  const send = () => {
    props.onChoose(draft().trim());
    draft.set("");
  };
  return (
    <Section title={t("gallery.composer.title")}>
      <View class="w-full max-w-xl gap-3">
        <View testID="composer-idle">
          <Composer
            label={t("gallery.composer.message")}
            placeholder={t("gallery.composer.placeholder")}
            value={draft()}
            onChange={(value) => draft.set(value)}
            onSend={send}
            leading={<AgentMenu />}
          />
        </View>
        <View testID="composer-working">
          <Composer
            label={t("gallery.composer.working")}
            placeholder={t("gallery.composer.working")}
            value={queued()}
            onChange={(value) => queued.set(value)}
            onSend={() => queued.set("")}
            working
            onStop={() => props.onChoose(t("ui.stop"))}
          />
        </View>
        <View testID="composer-disabled">
          <Composer
            label={t("gallery.composer.stopped")}
            placeholder={t("gallery.composer.stopped")}
            value=""
            onChange={() => {}}
            onSend={() => {}}
            disabled
          />
        </View>
      </View>
    </Section>
  );
}

function AgentMenu() {
  const agent = signal<"claude" | "codex">("claude");
  const chosen = () => t(`gallery.composer.${agent()}`);
  return (
    <Menu
      trigger={
        <Button label={chosen()} icon={ChevronDown} iconAtEnd size="small" variant="ghost" />
      }
    >
      <MenuItem
        label={t("gallery.composer.claude")}
        checked={agent() === "claude"}
        onSelect={() => agent.set("claude")}
      />
      <MenuItem
        label={t("gallery.composer.codex")}
        checked={agent() === "codex"}
        onSelect={() => agent.set("codex")}
      />
    </Menu>
  );
}
