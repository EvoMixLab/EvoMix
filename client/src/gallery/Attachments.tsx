import { computed, signal, View } from "nsh";
import type { PasteEvent, ViewRef } from "nsh";
import { t } from "nsh/i18n";
import { basename } from "path";
import { fileURLToPath } from "url";
import { AttachmentTile } from "../ui/attachment-tile";
import { Button } from "../ui/button";
import { Composer } from "../ui/composer";
import { PictureDialog } from "../ui/picture-dialog";
import { GONE, LOGIN, WHITEBOARD } from "./pictures";
import { Section } from "./Section";

interface Example {
  name: string;
  about: string;
  picture?: string;
  folder?: boolean;
  preparing?: boolean;
}

const examples = (): Example[] => [
  { name: t("gallery.attachments.login"), about: t("gallery.attachments.png"), picture: LOGIN },
  { name: t("gallery.attachments.old"), about: t("gallery.attachments.png"), picture: GONE },
  { name: t("gallery.attachments.requirements"), about: t("gallery.attachments.pdf") },
  { name: t("gallery.attachments.photo"), about: "", preparing: true },
  { name: t("gallery.attachments.shop"), about: t("gallery.attachments.smallPdf") },
  { name: t("gallery.attachments.design"), about: t("gallery.attachments.folder"), folder: true },
];

/** What people add to a message: in the composer, in a conversation, and large. */
export function Attachments(props: { onChoose: (name: string) => void }) {
  return (
    <Section title={t("gallery.attachments.title")}>
      <View class="w-full max-w-xl gap-3">
        <Adding onChoose={props.onChoose} />
        <Many />
        <Dropping />
        <Sent onChoose={props.onChoose} />
      </View>
    </Section>
  );
}

function Adding(props: { onChoose: (name: string) => void }) {
  const draft = signal("");
  // Two of them can have the same name.
  let last = 0;
  const numbered = (example: Example) => ({ ...example, id: (last += 1) });
  const added = signal(examples().map(numbered));
  const hasSome = computed(() => added().length > 0);
  const tiles = new Map<number, ViewRef>();
  const remove = (gone: number, hadFocus: boolean) => {
    const left = added().filter((_example, index) => index !== gone);
    added.set(left);
    const next = left[Math.min(gone, left.length - 1)];
    if (next && hadFocus) tiles.get(next.id)?.focus();
  };
  const paste = (pasted: PasteEvent) => {
    const names = pasted.uris.map((uri) => basename(fileURLToPath(uri)));
    // The text of files is only their names. Word and spreadsheets copy a picture of their text, and
    // some browsers the address of a picture.
    const hasAddress = pasted.files.length > 0 && /^https?:\/\/\S+$/.test(pasted.text.trim());
    if (names.length === 0 && pasted.text && !hasAddress) return pasted.text;
    names.push(...pasted.files.map((file) => file.name));
    const about = t("gallery.attachments.pdf");
    added.set([...added(), ...names.map((name) => numbered({ name, about }))]);
    return "";
  };
  return (
    <View testID="attachments-adding">
      <Composer
        label={t("gallery.attachments.message")}
        placeholder={t("gallery.attachments.message")}
        value={draft()}
        onChange={(value) => draft.set(value)}
        onSend={() => props.onChoose(t("ui.send"))}
        hasMore={hasSome()}
        canSend={!added().some((example) => example.preparing)}
        onPaste={paste}
        above={
          hasSome() ? (
            <Each of={added()} key={(example) => example.id}>
              {(example, index) => (
                <AttachmentTile
                  {...example()}
                  ref={(tile) => tiles.set(example().id, tile)}
                  onOpen={() => props.onChoose(example().name)}
                  onRemove={(hadFocus) => remove(index(), hadFocus)}
                />
              )}
            </Each>
          ) : undefined
        }
      />
    </View>
  );
}

function Many() {
  const names = Array.from({ length: 20 }, (_unused, index) =>
    t("gallery.attachments.numbered", { number: index + 1 }),
  );
  return (
    <View testID="attachments-many">
      <Composer
        label={t("gallery.attachments.many")}
        placeholder={t("gallery.attachments.many")}
        value=""
        onChange={() => {}}
        onSend={() => {}}
        hasMore
        canSend={false}
        above={
          <Each of={names}>
            {(name) => (
              <AttachmentTile
                name={name()}
                about={t("gallery.attachments.png")}
                picture={LOGIN}
                onOpen={() => {}}
                onRemove={() => {}}
              />
            )}
          </Each>
        }
      />
    </View>
  );
}

function Dropping() {
  return (
    <View testID="attachments-dropping">
      <Composer
        label={t("gallery.attachments.dropping")}
        placeholder={t("gallery.attachments.dropping")}
        value=""
        onChange={() => {}}
        onSend={() => {}}
        dropHint={t("gallery.attachments.drop")}
      />
    </View>
  );
}

function Sent(props: { onChoose: (name: string) => void }) {
  const shown = signal<string | null>(null);
  const pictures = [
    { id: "1", name: t("gallery.attachments.login"), picture: LOGIN },
    { id: "2", name: t("gallery.attachments.whiteboard"), picture: WHITEBOARD },
    { id: "3", name: t("gallery.attachments.old"), picture: GONE },
  ];
  const show = () => props.onChoose(pictures.find((it) => it.id === shown())?.name ?? "");
  return (
    <View class="flex-row flex-wrap items-end justify-end gap-2" testID="attachments-sent">
      <Each of={pictures}>
        {(picture) => (
          <AttachmentTile
            name={picture().name}
            picture={picture().picture}
            about={t("gallery.attachments.png")}
            framed
            onOpen={() => shown.set(picture().id)}
          />
        )}
      </Each>
      <AttachmentTile
        name={t("gallery.attachments.requirements")}
        about={t("gallery.attachments.pdf")}
        onOpen={() => props.onChoose(t("gallery.attachments.requirements"))}
      />
      <PictureDialog
        pictures={pictures}
        shown={shown()}
        onShow={(next) => shown.set(next)}
        actions={
          <>
            <Button label={t("gallery.attachments.show")} variant="outline" onPress={show} />
            <Button label={t("ui.close")} onPress={() => shown.set(null)} />
          </>
        }
      />
    </View>
  );
}
