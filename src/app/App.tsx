import { useState } from "react";
import { Capsule } from "../components/Capsule";
import { DetailCard } from "../components/DetailCard";
import { useUsageSnapshot } from "../hooks/useUsageSnapshot";
import { selectConstrainedWindow } from "../model/usage";
import "./App.css";

export default function App() {
  const snapshot = useUsageSnapshot();
  const [expanded, setExpanded] = useState(false);
  const constrainedWindow = snapshot
    ? selectConstrainedWindow(snapshot.windows)
    : undefined;

  return (
    <main className="monitor">
      <Capsule
        window={constrainedWindow}
        expanded={expanded}
        onToggle={() => setExpanded((value) => !value)}
      />
      {expanded && snapshot ? <DetailCard snapshot={snapshot} /> : null}
    </main>
  );
}
