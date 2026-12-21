import { useEffect, useState } from "react";
import { serviceAddress, serviceKind } from ".";
import { backend } from "../app/backend";
import { useRun } from "../app/report";
import { PencilIcon } from "../app/icons";
import type { Connection } from "../connection";

/**
 * A Service on the Organization page: name, kind, address, and Open for a web app (only while
 * its Connection is on) or Copy for the rest (always). A problem shows on a line below.
 */
export function ServiceRow({
  connection,
  index,
  onEdit,
}: {
  connection: Connection;
  index: number;
  onEdit: () => void;
}) {
  const run = useRun();
  const service = connection.services[index];
  const problem = connection.serviceProblems[index] ?? null;
  const address = serviceAddress(service, connection.localPort);
  const [copied, setCopied] = useState(false);
  const [announcement, setAnnouncement] = useState("");
  const problemId = `service-problem-${connection.id}-${index}`;

  useEffect(() => {
    if (!copied) return;
    const timer = window.setTimeout(() => setCopied(false), 2000);
    return () => window.clearTimeout(timer);
  }, [copied]);

  const copy = () =>
    run(async () => {
      await backend.copyService(connection.id, index, service.name);
      setCopied(true);
      // Emptied first, so the same words are announced again on a second copy.
      setAnnouncement("");
      window.setTimeout(
        () =>
          setAnnouncement(
            service.kind === "database"
              ? `Copied ${address}.`
              : `Copied the kubectl command for ${service.name}.`,
          ),
        50,
      );
    });

  const on = connection.state === "on";
  const describedBy = problem ? problemId : undefined;
  const action =
    service.kind === "webApp" ? (
      <button
        type="button"
        className="push service-action"
        aria-label={`Open ${service.name}`}
        aria-describedby={describedBy}
        title={on ? undefined : `Turn on ${connection.name} to open ${service.name}.`}
        disabled={!on}
        onClick={() => run(() => backend.openService(connection.id, index, service.name))}
      >
        Open
      </button>
    ) : (
      <button
        type="button"
        className="push service-action"
        aria-label={
          service.kind === "database"
            ? `Copy address: ${service.name}`
            : `Copy kubectl command: ${service.name}`
        }
        aria-describedby={describedBy}
        title={
          service.kind === "database"
            ? `Copies ${address}`
            : "Copies a kubectl command that sets this proxy on the cluster in your kubeconfig"
        }
        onClick={copy}
      >
        {copied ? "Copied" : "Copy"}
      </button>
    );

  return (
    <li className={problem ? "row service-row service-row-problem" : "row service-row"}>
      <span className="service-name">{service.name}</span>
      <span className="service-kind">{serviceKind(service)}</span>
      <code className="address">{address}</code>
      {action}
      <button
        type="button"
        className="icon-button"
        aria-label={`Edit ${service.name}`}
        title={`Edit ${service.name}`}
        onClick={onEdit}
      >
        <PencilIcon />
      </button>
      <span className="visually-hidden" role="status">
        {announcement}
      </span>
      {problem && (
        <p id={problemId} className="service-problem">
          {problem}
        </p>
      )}
    </li>
  );
}
