import { appInfo, mount, Text, View } from "nsh";
import { Window } from "nsh/desktop";
import { t } from "nsh/i18n";
import { Protocol } from "evomix-native";
import { ServerPanel } from "./src/components/ServerPanel";

const { version } = appInfo();
if (version === null) {
  throw new Error('nsh.json does not set "version"');
}

mount(() => (
  <Window id="main">
    <View class="flex-1 items-center justify-center gap-8 bg-background">
      <ServerPanel />
      <View class="items-center gap-1">
        <Text class="text-muted-foreground">{t("versions.app", { version })}</Text>
        <Text class="text-muted-foreground">
          {t("versions.protocol", { version: Protocol.version() })}
        </Text>
      </View>
    </View>
  </Window>
));
