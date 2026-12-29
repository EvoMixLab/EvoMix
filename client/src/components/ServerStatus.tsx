import { cleanup, effect, lifecycle, locale, resource, Text } from "nsh";
import { t } from "nsh/i18n";
import { Server } from "evomix-native";

const PAUSE = 5_000;

/** Asks the server again and again how it is, for as long as the window can be seen. */
export function ServerStatus(props: { address: string }) {
  const visible = () => lifecycle() !== "background";
  const status = resource(
    () => visible() && props.address,
    (address) => Server.check(address),
  );
  effect(() => {
    if (!visible() || status.loading()) return;
    const timer = setTimeout(status.refetch, PAUSE);
    cleanup(() => clearTimeout(timer));
  });

  const text = () => {
    const current = status();
    if (!current) return t("server.checking");
    const services = new Intl.ListFormat(locale()).format(current.unreachable);
    return t(`server.${current.state}`, { services });
  };

  return (
    <>
      <Text class="text-center text-foreground">{text()}</Text>
      <If when={status()?.reason}>
        {(reason) => <Text class="text-center text-muted-foreground">{reason()}</Text>}
      </If>
    </>
  );
}
