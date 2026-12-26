import { file } from "./core-db";
import { raft, users } from "../world";

const day = (d: string, t = "12:00") => `2026-${d}T${t}:00Z`;

// ---- A pull request with a long diff, so the Files tab virtualizes ----

function transitionTable(cases: number) {
  const states = ["Stable", "Joint", "Leaving"];
  const lines = [
    "@@ -0,0 +1,0 @@",
    "+//! Generated: every (from, to, event) transition of a joint configuration.",
    "+//! Regenerate with `cargo xtask joint-table`.",
    "+",
    "+use graftyard_raft::membership::{Config, Event, Membership};",
    "+",
  ];
  for (let i = 0; i < cases; i++) {
    const from = states[i % 3];
    const to = states[(i + 1) % 3];
    const voters = 3 + (i % 3) * 2;
    lines.push(
      "+#[test]",
      `+fn case_${String(i).padStart(3, "0")}_${from.toLowerCase()}_to_${to.toLowerCase()}() {`,
      `+    let mut m = Membership::with_voters(${voters});`,
      `+    m.apply(Event::Propose(Config::${to}));`,
      `+    assert_eq!(m.phase(), Config::${to}, "case ${i}: ${from} -> ${to}");`,
      `+    assert!(m.quorum_of(&[${Array.from({ length: Math.ceil(voters / 2) + 1 }, (_, k) => k + 1).join(", ")}]));`,
      "+}",
      "+",
    );
  }
  lines[0] = `@@ -0,0 +1,${lines.length - 1} @@`;
  return lines.join("\n");
}

export const raftPull = {
  number: 2,
  title: "Joint consensus for membership changes",
  body: "Adds joint configurations, so a membership change never loses quorum. Both the old and the new majority must agree while a joint config is active.\n\nThe transition table tests are generated (about 1,450 lines), which is a good stress test for the diff view.\n\nCloses #1.",
  author: users.lin,
  labels: ["perf"],
  head: "lin/joint-consensus",
  created: day("11-07", "09:30"),
  updated: day("11-08", "08:00"),
  files: [
    file(
      raft,
      "lin/joint-consensus",
      "crates/raft/src/membership.rs",
      "modified",
      `@@ -1,8 +1,34 @@
 pub struct Membership {
     pub voters: BTreeSet<NodeId>,
     pub learners: BTreeSet<NodeId>,
+    /// The configuration being moved to, while a change is in flight.
+    pub joining: Option<BTreeSet<NodeId>>,
 }
 
 impl Membership {
-    pub fn can_vote(&self, id: NodeId) -> bool { self.voters.contains(&id) }
+    pub fn can_vote(&self, id: NodeId) -> bool {
+        self.voters.contains(&id) || self.joining.as_ref().is_some_and(|j| j.contains(&id))
+    }
+
+    /// A quorum needs a majority of the old voters and, while joint, of the new ones too.
+    pub fn quorum_of(&self, acks: &[NodeId]) -> bool {
+        let majority = |set: &BTreeSet<NodeId>| {
+            acks.iter().filter(|a| set.contains(a)).count() * 2 > set.len()
+        };
+        majority(&self.voters) && self.joining.as_ref().map_or(true, majority)
+    }
+
+    pub fn phase(&self) -> Config {
+        match &self.joining {
+            None => Config::Stable,
+            Some(next) if next.is_subset(&self.voters) => Config::Leaving,
+            Some(_) => Config::Joint,
+        }
+    }
+}
+
+#[derive(Clone, Copy, Debug, PartialEq, Eq)]
+pub enum Config {
+    Stable,
+    Joint,
+    Leaving,
 }`,
    ),
    file(
      raft,
      "lin/joint-consensus",
      "crates/raft/src/lib.rs",
      "modified",
      `@@ -1,4 +1,5 @@
 pub mod lease;
 pub mod log;
+pub mod membership;
 pub mod read;
 pub mod transfer;`,
    ),
    file(
      raft,
      "lin/joint-consensus",
      "crates/raft/tests/joint_consensus.rs",
      "added",
      transitionTable(180),
    ),
  ],
};
