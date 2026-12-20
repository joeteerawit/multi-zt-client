import { createContext, useContext } from "react";
import { asRefusal } from "./backend";

/** Shows a command's refusal at the top of the window. */
export const ReportContext = createContext<(message: string) => void>(() => {});

/** Runs a command and reports its refusal, if any. */
export function useRun() {
  const report = useContext(ReportContext);
  return (work: () => Promise<unknown>) => {
    work().catch((error: unknown) => {
      const refusal = asRefusal(error);
      report(refusal.message ?? refusal.problems.map((p) => p.message).join(" "));
    });
  };
}
