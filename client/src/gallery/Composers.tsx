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
            stopHint={t("gallery.composer.stopHint")}
            onStop={() => props.onChoose(t("ui.stop"))}
          />
        </View>
        <NotReady onChoose={props.onChoose} />
        <Stopping onChoose={props.onChoose} />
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

/** Text can be written before anything can be sent, such as before a folder is chosen. */
function NotReady(props: { onChoose: (name: string) => void }) {
  const draft = signal("");
  return (
    <View testID="composer-not-ready">
      <Composer
        label={t("gallery.composer.noFolder")}
        placeholder={t("gallery.composer.noFolder")}
        value={draft()}
        onChange={(value) => draft.set(value)}
        onSend={() => props.onChoose(draft().trim())}
        canSend={false}
      />
    </View>
  );
}

/** While the agent stops, Stop shows that it is at work, and nothing can be sent. */
function Stopping(props: { onChoose: (name: string) => void }) {
  const draft = signal("");
  return (
    <View testID="composer-stopping">
      <Composer
        label={t("gallery.composer.stopping")}
        placeholder={t("gallery.composer.stopping")}
        value={draft()}
        onChange={(value) => draft.set(value)}
        onSend={() => props.onChoose(draft().trim())}
        working
        stopping
        stopHint={t("gallery.composer.stopHint")}
        onStop={() => props.onChoose(t("ui.stop"))}
      />
    </View>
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
