import { useEffect, useState } from "react";
import { cloudApi, onCloudChanged, type CloudStatus } from "./api";

/** Whether sync is available and who's signed in, kept current. */
export function useCloud(): CloudStatus | null {
  const [status, setStatus] = useState<CloudStatus | null>(null);
  useEffect(() => {
    let live = true;
    void cloudApi.status().then((s) => live && setStatus(s));
    const stop = onCloudChanged(setStatus);
    return () => {
      live = false;
      stop();
    };
  }, []);
  return status;
}
