import { File as FileIcon, Folder, ImageOff, LoaderCircle, X } from "lucide";
import { cleanup, Image, keymap, signal, Text, View } from "nsh";
import type { ViewRef } from "nsh";
import { Button as BaseButton } from "nsh/base";
import { t } from "nsh/i18n";
import { Icon } from "./icon";
import { quick } from "./motion";

export interface AttachmentTileProps {
  name: string;
  /** Below the name on a card, such as "PDF, 2.4 MB". */
  about: string;
  /** The address of a picture. Without one, the tile is a card. */
  picture?: string;
  folder?: boolean;
  /** The host still takes it in. */
  preparing?: boolean;
  /** The whole picture in a frame, as in a conversation. Otherwise it is cut to a square. */
  framed?: boolean;
  onOpen: () => void;
  /**
   * Shows the cross. The Delete keys do the same. If the tile had the focus, the screen has to give
   * it to another one. Otherwise a person may be writing.
   */
  onRemove?: (hadFocus: boolean) => void;
  ref?: (tile: ViewRef) => void;
}

const TILE = `overflow-hidden rounded-md border border-border ${quick} focus-visible:outline-2 focus-visible:outline-ring`;
const PICTURE = "bg-secondary hover:opacity-90 active:opacity-80";
const CARD =
  "h-14 max-w-50 flex-row items-center gap-2 bg-card pl-2 hover:bg-accent active:bg-accent";

/** Something that a person adds to a message, or has sent with it. */
export function AttachmentTile(props: AttachmentTileProps) {
  const { isBroken, failed } = useBroken(() => props.picture);
  const { focused, blurred, remove } = bindDelete((hadFocus) => props.onRemove?.(hadFocus));
  const inFrame = () => Boolean(props.framed && props.picture && !props.preparing);
  const shows = () => Boolean(props.picture && !props.preparing && !isBroken());
  const about = () => {
    if (props.preparing) return t("attachment.preparing");
    return isBroken() ? t("attachment.broken") : props.about;
  };
  const look = () => {
    if (inFrame()) return `${PICTURE} h-24 w-38 items-center justify-center`;
    if (shows()) return `${PICTURE} size-14`;
    return `${CARD} ${props.onRemove ? "pr-7" : "pr-3"}`;
  };
  return (
    <View>
      <BaseButton
        ref={(tile) => props.ref?.(tile)}
        class={`${TILE} ${look()}`}
        accessibilityLabel={
          shows()
            ? t("attachment.picture", { name: props.name })
            : t("attachment.card", { name: props.name, about: about() })
        }
        busy={Boolean(props.preparing)}
        onFocusIn={focused}
        onFocusOut={blurred}
        onPress={() => {
          if (!props.preparing) props.onOpen();
        }}
      >
        <If when={shows()} else={<Words tile={props} about={about()} broken={isBroken()} />}>
          <Image
            class={`size-full ${props.framed ? "object-contain" : "object-cover"}`}
            src={props.picture}
            onError={failed}
          />
        </If>
      </BaseButton>
      <If when={props.onRemove}>
        <Cross name={props.name} onPress={remove} />
      </If>
    </View>
  );
}

function bindDelete(onRemove: (hadFocus: boolean) => void) {
  let unbind: (() => void) | undefined;
  const remove = () => onRemove(unbind !== undefined);
  const blurred = () => {
    unbind?.();
    unbind = undefined;
  };
  const focused = () => {
    blurred();
    unbind = keymap.bind({ backspace: remove, delete: remove }, { forFocus: true });
  };
  // A tile that disappears hears that it lost the focus only if something else gets it.
  cleanup(blurred);
  return { focused, blurred, remove };
}

function Words(props: { tile: AttachmentTileProps; about: string; broken: boolean }) {
  const icon = () => {
    if (props.broken) return ImageOff;
    return props.tile.folder ? Folder : FileIcon;
  };
  return (
    <If
      when={props.broken && props.tile.framed}
      else={
        <>
          <View class="size-9 items-center justify-center rounded-sm bg-secondary">
            <If
              when={props.tile.preparing}
              else={<Icon icon={icon()} class="size-4 tint-muted-foreground" />}
            >
              <Icon
                icon={LoaderCircle}
                class="size-4 animate-spin tint-muted-foreground motion-reduce:animate-none"
              />
            </If>
          </View>
          <View class="shrink">
            <FileName name={props.tile.name} class="text-sm font-medium text-foreground" />
            <Text class="line-clamp-2 text-xs text-muted-foreground">{props.about}</Text>
          </View>
        </>
      }
    >
      <Text class="p-2 text-center text-xs text-muted-foreground">{props.about}</Text>
    </If>
  );
}

function Cross(props: { name: string; onPress: () => void }) {
  return (
    <BaseButton
      class="absolute right-1 top-1 size-4.5 items-center justify-center rounded-full border border-background bg-foreground hover:opacity-90 active:opacity-80"
      accessibilityLabel={t("attachment.remove", { name: props.name })}
      // Tab would stop twice at each tile, and the Delete keys do the same.
      focusable={false}
      hitSlop={3}
      onPress={props.onPress}
    >
      <Icon icon={X} class="size-3 tint-background" />
    </BaseButton>
  );
}

export function useBroken(picture: () => string | undefined) {
  // The address, because a list reuses its rows for other pictures.
  const broken = signal<string>();
  return {
    isBroken: () => picture() !== undefined && broken() === picture(),
    failed: () => broken.set(picture()),
  };
}

/** Letters that are as wide as two others. */
const WIDE =
  /[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Hangul}\p{Emoji_Presentation}]/u;
/** What belongs to the letter before it, such as an accent. */
const ADDED = /[\p{M}\p{Emoji_Modifier}\u200d]/u;
/** With these, `exe.jpg` could be the end of a name that people read as `gpj.exe`. */
const TRICKS = /[\p{Cc}\u061c\u200e\u200f\u2028-\u202e\u2066-\u2069]/gu;
/** The parts of these names would stand in the wrong order. */
const RIGHT_TO_LEFT = /[\p{Script=Arabic}\p{Script=Hebrew}]/u;

/** The beginning of a name, and an ending that is as wide as nine letters. */
function split(name: string) {
  const letters = RIGHT_TO_LEFT.test(name) ? [] : [...name];
  let start = letters.length;
  for (let room = 9; start > 0 && room > 0; start--) {
    room -= WIDE.test(letters[start - 1]) ? 2 : 1;
  }
  while (start > 0 && (ADDED.test(letters[start]) || letters[start - 1] === "\u200d")) start--;
  if (start === 0) return { beginning: name, ending: "" };
  return { beginning: letters.slice(0, start).join(""), ending: letters.slice(start).join("") };
}

/** A name on one line. If it is too long, its ending stays, because that says what the file is. */
export function FileName(props: { name: string; class: string }) {
  // nsh cuts a text only at its end.
  const parts = () => split(props.name.replace(TRICKS, ""));
  return (
    <View class="flex-row">
      <Text class={`shrink truncate ${props.class}`}>{parts().beginning}</Text>
      <If when={parts().ending}>{(ending) => <Text class={props.class}>{ending()}</Text>}</If>
    </View>
  );
}
