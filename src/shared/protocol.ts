/* Generated from protocol/messages.schema.json by protocol/gen.ps1. Do not edit. */

/**
 * Every text frame between the Rust hub and the Python sidecar. Binary frames (audio/images) are raw and are not described here. Edit this file first; run protocol/gen.ps1 to regenerate the TS and Python types.
 */
export type CueMessage = Hello | HelloOk | Request | Result | Error | Cancelled;

/**
 * First frame from the client. Anything else, or a wrong token, closes the socket with code 4401.
 */
export interface Hello {
  type: "hello";
  token: string;
}
export interface HelloOk {
  type: "hello_ok";
  version: string;
}
/**
 * A newer request of the same kind cancels the older one that is still running.
 */
export interface Request {
  type: "request";
  id: string;
  kind: string;
  payload?: {};
}
export interface Result {
  type: "result";
  id: string;
  kind: string;
  payload?: {};
}
export interface Error {
  type: "error";
  id: string;
  code: "bad_request" | "unknown_kind" | "internal";
  message: string;
}
/**
 * The request was superseded by a newer one of the same kind.
 */
export interface Cancelled {
  type: "cancelled";
  id: string;
  kind: string;
}
