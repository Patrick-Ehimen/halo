import {
  commands,
  events,
  type CalendarStatus_Serialize,
  type CloudStatus_Serialize,
  type IpcError,
} from "@halo/core";

export type CloudStatus = CloudStatus_Serialize;
export type CalendarStatus = CalendarStatus_Serialize;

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

export const calendarApi = {
  status: () => commands.calendarStatus(),
  connect: () => unwrap(commands.calendarConnect()),
  refresh: () => commands.calendarRefresh(),
  disconnect: () => unwrap(commands.calendarDisconnect()),
};

/** Follows the Google Calendar connection and imports. */
export function onCalendarChanged(handler: (status: CalendarStatus) => void): () => void {
  const pending = events.calendarStatus.listen((e) => handler(e.payload));
  return () => void pending.then((unlisten) => unlisten());
}

/** Follows sign-in and sign-out from any window. */
export function onCloudChanged(handler: (status: CloudStatus) => void): () => void {
  const pending = events.cloudStatus.listen((e) => handler(e.payload));
  return () => void pending.then((unlisten) => unlisten());
}
