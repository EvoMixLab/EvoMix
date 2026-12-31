import { ChevronDown } from "lucide";
import { FileDialog } from "nsh/desktop";
import { t } from "nsh/i18n";
import { folderName, shortPath } from "../format";
import { choose, folder, folders } from "../store/new-session";
import { Button } from "../ui/button";
import { Menu, MenuItem, MenuSeparator } from "../ui/menu";

async function chooseAnother() {
  const chosen = await FileDialog.openFolder();
  if (chosen !== null) choose({ folder: chosen });
}

/** Where the agent will work. */
export function FolderMenu() {
  const label = () => {
    const chosen = folder();
    return chosen === null ? t("newSession.chooseFolder") : folderName(chosen);
  };
  return (
    <Menu
      trigger={
        <Button label={label()} icon={ChevronDown} iconAtEnd variant="ghost" size="small" />
      }
    >
      <Each of={folders()}>
        {(path) => (
          <MenuItem
            label={shortPath(path())}
            checked={path() === folder()}
            onSelect={() => choose({ folder: path() })}
          />
        )}
      </Each>
      <If when={folders().length > 0}>
        <MenuSeparator />
      </If>
      <MenuItem label={t("newSession.anotherFolder")} onSelect={() => void chooseAnother()} />
    </Menu>
  );
}
