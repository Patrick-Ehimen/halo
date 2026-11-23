import { commands, events, type CloudStatus_Serialize, type IpcError } from "@halo/core";

export type CloudStatus = CloudStatus_Serialize;

type CommandResult<T> = { status: "ok"; data: T } | { status: "error"; error: IpcError };

async function unwrap<T>(call: Promise<CommandResult<T>>): Promise<T> {
  const result = await call;
  if (result.status === "error") throw new Error(result.error.message);
  return result.data;
}

export const cloudApi = {
  status: () => commands.cloudStatus(),
  sendCode: (email: string) => unwrap(commands.cloudSendCode(email)),
  verify: (email: string, code: string) => unwrap(commands.cloudVerify(email, code)),
  signOut: () => unwrap(commands.cloudSignOut()),
  syncNow: () => commands.cloudSyncNow(),
};

/** Follows sign-in and sign-out from any window. */
export function onCloudChanged(handler: (status: CloudStatus) => void): () => void {
  const pending = events.cloudStatus.listen((e) => handler(e.payload));
  return () => void pending.then((unlisten) => unlisten());
}
