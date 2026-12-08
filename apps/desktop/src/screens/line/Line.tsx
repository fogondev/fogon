import { useParams } from "react-router";
import { Placeholder } from "../Placeholder.tsx";

/** The line: every station, or one agent's station when the route names it. */
export function Line() {
  const { agent } = useParams();
  return (
    <Placeholder title="The line">
      {agent === undefined ? undefined : `Station ${agent}`}
    </Placeholder>
  );
}
