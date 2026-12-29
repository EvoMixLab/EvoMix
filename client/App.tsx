import { appInfo, mount, signal, Text, View } from "nsh";
import { Window } from "nsh/desktop";
import { t } from "nsh/i18n";
import { Protocol } from "evomix-native";
import { ServerPanel } from "./src/components/ServerPanel";
import { Gallery } from "./src/gallery/Gallery";
import { Button } from "./src/ui/button";

const { version, development } = appInfo();
if (version === null) {
  throw new Error('nsh.json does not set "version"');
}

mount(() => {
  const gallery = signal(false);
  return (
    <Window id="main">
      <View class="flex-1 items-center justify-center gap-8 bg-background">
        <If
          when={gallery()}
          else={
            <>
              <ServerPanel />
              <View class="items-center gap-1">
                <Text class="text-muted-foreground">{t("versions.app", { version })}</Text>
                <Text class="text-muted-foreground">
                  {t("versions.protocol", { version: Protocol.version() })}
                </Text>
                <If when={development}>
                  <Button
                    label={t("gallery.open")}
                    variant="ghost"
                    size="small"
                    onPress={() => gallery.set(true)}
                  />
                </If>
              </View>
            </>
          }
        >
          <Gallery onBack={() => gallery.set(false)} />
        </If>
      </View>
    </Window>
  );
});
