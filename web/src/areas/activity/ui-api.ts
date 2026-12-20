import createClient from "openapi-fetch";
import { waitForMocks, type Schemas } from "@/api/client";

// The private /_t/ui API for what GHES 3.22's REST API has no endpoint for but its web
// UI does: done notifications and mark as unread.
// Hand-written in openapi-typescript's shape so openapi-fetch and openapi-msw type it.

type Thread = Schemas["thread"];

type NoParams = { query?: never; header?: never; path?: never; cookie?: never };
type ThreadPath = { query?: never; header?: never; path: { thread_id: string }; cookie?: never };
type Json<T> = { headers: { [name: string]: unknown }; content: { "application/json": T } };
type NoContent = { headers: { [name: string]: unknown }; content?: never };

export type UiPaths = {
  "/notifications/done": {
    get: { parameters: NoParams; requestBody?: never; responses: { 200: Json<Thread[]> } };
  };
  // Moves a done thread back to the inbox, as the web UI's "Move to inbox" does.
  "/notifications/done/{thread_id}": {
    delete: {
      parameters: ThreadPath;
      requestBody?: never;
      responses: { 204: NoContent; 404: Json<Schemas["basic-error"]> };
    };
  };
  // The web UI's "Mark as unread"; GHES's REST API only marks threads read.
  "/notifications/threads/{thread_id}/unread": {
    put: {
      parameters: ThreadPath;
      requestBody?: never;
      responses: { 204: NoContent; 404: Json<Schemas["basic-error"]> };
    };
  };
};

export const UI_BASE = "/_t/ui";

export const ui = createClient<UiPaths>({ baseUrl: UI_BASE });
ui.use(waitForMocks);
