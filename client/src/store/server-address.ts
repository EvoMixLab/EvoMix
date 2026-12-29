import { resource, Storage } from "nsh";

const KEY = "server.address";

/** `null` when no address was saved yet, `undefined` until the storage has been read. */
export const serverAddress = resource(() => Storage.getItem(KEY));

/** Fails when the storage of the app is full. */
export async function saveServerAddress(address: string) {
  await Storage.setItem(KEY, address);
  serverAddress.mutate(address);
}
