/* Generated from protocol/messages.schema.json by protocol/gen.ps1. Do not edit. */

/**
 * Every text frame between the Rust hub and the Python sidecar. Binary frames (audio/images) are raw and are not described here. Edit this file first; run protocol/gen.ps1 to regenerate the TS and Python types.
 */
export type CueMessage = Hello | HelloOk | Request | Result | Error | Cancelled | Event;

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
/**
 * Pushed by the sidecar, not tied to a request. transcript payload: {channel: me|remote, line_id: int, text, final: bool, t_ms: int}. audio_status payload: {state: loading|listening|stopped|error, mic?: string, loopback?: string, message?: string}. answer payload: {request_id: string, bullets: string[], code?: {lang, text}, done: bool, error?: string}; sent while the model streams, the last one has done=true.
 */
export interface Event {
  type: "event";
  kind: "transcript" | "audio_status" | "answer";
  payload: {};
}
