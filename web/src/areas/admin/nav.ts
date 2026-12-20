import {
  ArrowDataTransferHorizontalIcon,
  BookOpen01Icon,
  Building03Icon,
  DashboardSquare01Icon,
  Database01Icon,
  Robot01Icon,
  ShieldUserIcon,
  UserGroupIcon,
} from "@hugeicons/core-free-icons";
import type { NavEntry } from "../nav";

export const nav: NavEntry[] = [
  {
    slot: "user-menu",
    label: "Site admin",
    to: "/stafftools",
    icon: ShieldUserIcon,
    order: 90,
    group: "Settings",
  },

  {
    slot: "admin",
    group: "Site",
    label: "Overview",
    to: "/stafftools/overview",
    icon: DashboardSquare01Icon,
    order: 0,
  },

  {
    slot: "admin",
    group: "People",
    label: "Users",
    to: "/stafftools/users",
    icon: UserGroupIcon,
    order: 30,
    match: ["/stafftools/users/$username"],
  },
  {
    slot: "admin",
    group: "People",
    label: "Organizations",
    to: "/stafftools/organizations",
    icon: Building03Icon,
    order: 31,
  },

  {
    slot: "admin",
    group: "Code",
    label: "Repositories",
    to: "/stafftools/repositories",
    icon: Database01Icon,
    order: 50,
  },

  {
    slot: "admin",
    group: "Operations",
    label: "Migrations",
    to: "/stafftools/migrations",
    icon: ArrowDataTransferHorizontalIcon,
    order: 70,
  },

  {
    slot: "admin",
    group: "Graftyard",
    label: "Agent apps",
    to: "/stafftools/agents/apps",
    icon: Robot01Icon,
    order: 80,
  },
  {
    slot: "admin",
    group: "Graftyard",
    label: "Release log",
    to: "/stafftools/release",
    icon: BookOpen01Icon,
    order: 81,
  },
];
