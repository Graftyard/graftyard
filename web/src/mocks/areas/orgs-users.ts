import { gate, http, notFound, page, unprocessable } from "../http";
import { me, type Repository } from "../world";
import { db } from "./core-db";
import { sortRepos } from "./orgs";
import {
  allUsers,
  canon,
  findOrg,
  ownerKey,
  findUser,
  follows,
  liveOrgs,
  minimalRepo,
  orgAsUser,
  orgSimple,
  publicUser,
  reachable,
} from "./orgs-db";

// People: the instance's user list, each user's profile, follows, repositories, and
// organizations.

const viewer = me.login;

// What the viewer may see of a user's or the org's repositories: public ones, plus private
// and internal ones they own or reach through the org.
function visibleTo(full: string): Repository | undefined {
  const [owner, name] = full.split("/");
  const r = db.state(owner, name)?.repo;
  if (!r) return undefined;
  if (r.visibility === "public" || ownerKey(r.owner.login) === viewer) return r;
  return reachable(viewer).has(r.full_name.toLowerCase()) ? r : undefined;
}

function reposOf(login: string, type: string | null) {
  const owned = db
    .repos()
    .filter((r) => ownerKey(r.owner.login) === login && visibleTo(r.full_name));
  if (type === "member") {
    return [...reachable(login).keys()].flatMap((full) => visibleTo(full) ?? []);
  }
  if (type === "all") {
    const member = [...reachable(login).keys()].flatMap((full) => visibleTo(full) ?? []);
    return [...owned, ...member.filter((r) => !owned.includes(r))];
  }
  return owned;
}

export const handlers = [
  http.get("/users", async ({ query, response }) => {
    const fault = await gate("users");
    if (fault) return response.untyped(fault);
    const since = Number(query.get("since")) || 0;
    const perPage = Math.min(100, Number(query.get("per_page")) || 30);
    const list = allUsers().sort((a, b) => a.id - b.id);
    return response(200).json(list.filter((u) => u.id > since).slice(0, perPage));
  }),

  http.get("/users/{username}", async ({ params, response }) => {
    const fault = await gate("users-profile");
    if (fault) return response.untyped(fault);
    const o = findOrg(params.username);
    if (o) return response(200).json(orgAsUser(o));
    const u = findUser(params.username);
    return u ? response(200).json(publicUser(u)) : response.untyped(notFound());
  }),

  http.get("/users/{username}/repos", async ({ params, query, response }) => {
    const fault = await gate("users-repos");
    if (fault) return response.untyped(fault);
    const o = findOrg(params.username);
    const login = o ? o.org.login : canon(params.username);
    if (!findUser(params.username) && !o) return response.untyped(notFound());
    const mine = reachable(viewer);
    const list = sortRepos(
      reposOf(login, query.get("type")),
      query.get("sort") ?? "full_name",
      query.get("direction"),
    );
    return response(200).json(
      page(list, query).map((r) => minimalRepo(r, mine.get(r.full_name.toLowerCase()))),
    );
  }),

  http.get("/users/{username}/orgs", async ({ params, query, response }) => {
    const fault = await gate("users-orgs");
    if (fault) return response.untyped(fault);
    const login = canon(params.username);
    if (!findUser(params.username)) return response.untyped(notFound());
    // Public memberships only, unless the viewer asks about themself.
    const shows = liveOrgs().filter(
      (o) => o.members.has(login) && (login === viewer || o.publicMembers.has(login)),
    );
    return response(200).json(page(shows.map(orgSimple), query));
  }),

  http.get("/users/{username}/followers", async ({ params, query, response }) => {
    const fault = await gate("users-followers");
    if (fault) return response.untyped(fault);
    if (!findUser(params.username)) return response.untyped(notFound());
    return response(200).json(page(follows.followers(canon(params.username)), query));
  }),

  http.get("/users/{username}/following", async ({ params, query, response }) => {
    const fault = await gate("users-following");
    if (fault) return response.untyped(fault);
    if (!findUser(params.username)) return response.untyped(notFound());
    return response(200).json(page(follows.following(canon(params.username)), query));
  }),

  http.get("/users/{username}/following/{target_user}", async ({ params, response }) => {
    const fault = await gate("users-following");
    if (fault) return response.untyped(fault);
    return follows.isFollowing(canon(params.username), canon(params.target_user))
      ? response(204).empty()
      : response(404).empty();
  }),

  http.get("/user/followers", async ({ query, response }) => {
    const fault = await gate("users-followers");
    if (fault) return response.untyped(fault);
    return response(200).json(page(follows.followers(viewer), query));
  }),

  http.get("/user/following", async ({ query, response }) => {
    const fault = await gate("users-following");
    if (fault) return response.untyped(fault);
    return response(200).json(page(follows.following(viewer), query));
  }),

  http.get("/user/following/{username}", async ({ params, response }) => {
    const fault = await gate("users-follow-status");
    if (fault) return response.untyped(fault);
    return follows.isFollowing(viewer, canon(params.username))
      ? response(204).empty()
      : response.untyped(notFound());
  }),

  http.put("/user/following/{username}", async ({ params, response }) => {
    const fault = await gate("users-follow");
    if (fault) return response.untyped(fault);
    const login = canon(params.username);
    if (!findUser(params.username)) return response.untyped(notFound());
    if (login === viewer) return response.untyped(unprocessable("Follow", "username", "invalid"));
    follows.follow(viewer, login);
    me.following = follows.following(viewer).length;
    return response(204).empty();
  }),

  http.delete("/user/following/{username}", async ({ params, response }) => {
    const fault = await gate("users-unfollow");
    if (fault) return response.untyped(fault);
    const login = canon(params.username);
    if (!findUser(params.username)) return response.untyped(notFound());
    follows.unfollow(viewer, login);
    me.following = follows.following(viewer).length;
    return response(204).empty();
  }),
];
