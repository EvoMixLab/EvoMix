import { ChevronDown } from "lucide";
import { t } from "nsh/i18n";
import { loadModels, models } from "../store/agents";
import { agent, choose, model } from "../store/new-session";
import { Button } from "../ui/button";
import { Menu, MenuItem } from "../ui/menu";

/** With which model the agent will work. */
export function ModelMenu() {
  const answer = () => {
    const chosen = agent();
    return chosen === null ? undefined : models(chosen);
  };
  const load = () => {
    const chosen = agent();
    if (chosen !== null) void loadModels(chosen);
  };
  return (
    <Menu
      onOpen={load}
      trigger={
        <Button
          label={model()?.name ?? t("newSession.defaultModel")}
          icon={ChevronDown}
          iconAtEnd
          variant="ghost"
          size="small"
          disabled={agent() === null}
        />
      }
    >
      <MenuItem
        label={t("newSession.defaultModel")}
        checked={model() === null}
        onSelect={() => choose({ model: null })}
      />
      <Each of={answer()?.models ?? []}>
        {(offered) => (
          <MenuItem
            label={offered().name}
            checked={offered().id === model()?.id}
            onSelect={() => choose({ model: offered() })}
          />
        )}
      </Each>
      <If when={!answer()}>
        <MenuItem label={t("newSession.loadingModels")} disabled />
      </If>
      <If when={answer()?.problem}>
        <MenuItem label={t("newSession.noModels")} disabled />
      </If>
    </Menu>
  );
}
