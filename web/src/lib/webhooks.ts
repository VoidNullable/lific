// Webhook settings API: one configuration per scope (the instance, or one
// project), read with the ordinary session. Saving and sending a test need a
// recent sign-in; callers handle that refusal with lib/reauth.
import { request } from "./api";
import { webhookPath, type WebhookConfig, type WebhookPut, type WebhookScope } from "./webhookDraft";

export function getWebhook(scope: WebhookScope) {
  return request<WebhookConfig>(webhookPath(scope));
}

/** Replace the scope's whole configuration. `secret` goes out only when the
 *  body carries one; it is never echoed back. */
export function saveWebhook(scope: WebhookScope, body: WebhookPut) {
  return request<WebhookConfig>(webhookPath(scope), {
    method: "PUT",
    body: JSON.stringify(body),
  });
}

/** Queue a test delivery to the saved configuration. */
export function sendWebhookTest(scope: WebhookScope) {
  return request<WebhookConfig>(`${webhookPath(scope)}/test`, {
    method: "POST",
    body: "{}",
  });
}
