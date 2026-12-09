import { useParams } from "react-router";
import { Placeholder } from "../Placeholder.tsx";

/** The brigade (read-only): everyone, or one agent when the route names it. */
export function Brigade() {
  const { agent } = useParams();
  return (
    <Placeholder title="Brigade">{agent === undefined ? undefined : `Agent ${agent}`}</Placeholder>
  );
}
