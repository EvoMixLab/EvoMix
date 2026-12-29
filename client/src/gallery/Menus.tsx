import { ChevronDown, Ellipsis, Pencil, Share, Trash2 } from "lucide";
import { signal, View } from "nsh";
import { t } from "nsh/i18n";
import { Button } from "../ui/button";
import { Menu, MenuItem, MenuSeparator } from "../ui/menu";
import { Section } from "./Section";

export function Menus(props: { onChoose: (name: string) => void }) {
  return (
    <Section title={t("gallery.menus.title")}>
      <View class="flex-row gap-2">
        <ActionMenu onChoose={props.onChoose} />
        <ModelMenu />
      </View>
    </Section>
  );
}

function ActionMenu(props: { onChoose: (name: string) => void }) {
  const choose = (name: string) => () => props.onChoose(name);
  return (
    <Menu trigger={<Button label={t("gallery.menus.actions")} icon={Ellipsis} variant="outline" />}>
      <MenuItem
        label={t("gallery.menus.rename")}
        icon={Pencil}
        onSelect={choose(t("gallery.menus.rename"))}
      />
      <MenuItem label={t("gallery.menus.export")} icon={Share} disabled />
      <MenuSeparator />
      <MenuItem
        label={t("gallery.menus.remove")}
        icon={Trash2}
        destructive
        onSelect={choose(t("gallery.menus.remove"))}
      />
    </Menu>
  );
}

function ModelMenu() {
  const model = signal<"small" | "large">("small");
  return (
    <Menu
      trigger={
        <Button label={t("gallery.menus.model")} icon={ChevronDown} iconAtEnd variant="outline" />
      }
    >
      <MenuItem
        label={t("gallery.menus.small")}
        checked={model() === "small"}
        onSelect={() => model.set("small")}
      />
      <MenuItem
        label={t("gallery.menus.large")}
        checked={model() === "large"}
        onSelect={() => model.set("large")}
      />
    </Menu>
  );
}
