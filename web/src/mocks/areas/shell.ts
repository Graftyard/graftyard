import { gate, http, notFound } from "../http";
import { me } from "../world";
import { canon, findOrg, liveOrgs, orgSimple } from "./orgs-db";

// What the shared layouts read: the organization header and the viewer's organizations.
export const handlers = [
  http.get("/orgs/{org}", async ({ params, response }) => {
    const fault = await gate("org");
    if (fault) return response.untyped(fault);
    const o = findOrg(params.org);
    return o ? response(200).json(o.org) : response.untyped(notFound());
  }),

  http.get("/user/orgs", async ({ response }) => {
    const fault = await gate("orgs");
    if (fault) return response.untyped(fault);
    const viewer = canon(me.login);
    return response(200).json(
      liveOrgs()
        .filter((o) => o.members.has(viewer))
        .map(orgSimple),
    );
  }),
];
