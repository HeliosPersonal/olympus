// Fictional observations grounded in the architecture of each repository.
// Each row has an independent baseline, threshold and corroborating signal.
export const scenarios = {
  overflow: [
    {
      code: "chat-pool",
      env: "production",
      resource: "chat-svc",
      type: "database",
      scope: "Chat storage",
      severity: "critical",
      error: "Connection pool exhausted",
      stack:
        "Npgsql.NpgsqlException: pool wait timed out after 15 s → Npgsql.PoolingDataSource.Get → Chat topic query → Chat request",
      metric: "db.client.connections.in_use",
      unit: "connections",
      readings: [48, 50, 49, 50],
      age: 23,
      count: 6,
      recurring: true,
      diagnostic: {
        metric: "db.idle_transaction.age",
        value: 125,
        limit: 60,
        unit: "s",
      },
      cause: "A cancelled chat request keeps its database session open",
      evidence:
        "Idle transaction age outlasts the request timeout while the chat pool is at capacity",
      fix: "Dispose sessions after each request",
      criteria:
        "Cancelling a chat stream releases its database scope. At the configured pool size, the next request acquires a session within the request timeout.",
    },
    {
      code: "ollama-first-token",
      env: "staging",
      resource: "chat-svc",
      type: "dependency",
      scope: "Ollama inference",
      severity: "warning",
      error: "First token exceeded the staging timeout",
      stack:
        "TaskCanceledException: stream deadline elapsed → Ollama response stream → Chat token reader → SSE writer",
      metric: "gen_ai.first_token.duration",
      unit: "s",
      readings: [10.8, 11.4, 9.7],
      age: 74,
      count: 2,
      diagnostic: {
        metric: "ollama.model.load_duration",
        value: 9.1,
        limit: 5,
        unit: "s",
      },
      cause: "A cold model load consumes the first-token timeout budget",
      evidence:
        "Model-load time dominates the first-token span on the initial request",
      fix: "Separate model warm-up from chat stream timeout",
      criteria:
        "A cold-model request reports loading, and a warm request returns its first token within the staging timeout.",
    },
    {
      code: "mail-delivery",
      env: "production",
      resource: "notification-svc",
      type: "queue",
      scope: "Mail delivery",
      severity: "warning",
      error: "Notification redelivery after Mailgun timeout",
      stack:
        "HttpRequestException: downstream timeout → Mailgun delivery → Wolverine message handler → RabbitMQ redelivery",
      metric: "messaging.delivery.attempts",
      unit: "attempts",
      readings: [3, 2, 4],
      age: 187,
      count: 3,
      diagnostic: {
        metric: "http.client.request.duration",
        value: 31.6,
        limit: 30,
        unit: "s",
      },
      cause: "A downstream mail timeout leaves delivery status unresolved",
      evidence:
        "Repeated delivery IDs coincide with the downstream request deadline",
      fix: "Deduplicate mail delivery retries by message ID",
      criteria:
        "One simulated Mailgun timeout creates a retriable delivery record, and a redelivery never sends an already acknowledged notification.",
    },
  ],
  learning: [
    {
      code: "telegram-throttle",
      env: "production",
      resource: "constant-learning",
      type: "dependency",
      scope: "Personal reminders",
      severity: "error",
      error: "Telegram deferred a reminder batch",
      stack:
        "TelegramDeliveryException: RetryAfter → TelegramClient → ReminderHandler → scheduled reminder dispatch",
      metric: "telegram.retry_after.duration",
      unit: "s",
      readings: [18, 23, 21, 26],
      age: 14,
      count: 4,
      recurring: true,
      diagnostic: {
        metric: "reminder.delivery.retry_delay_shortfall",
        value: 17,
        limit: 1,
        unit: "s",
      },
      cause: "Reminder retries resume before Telegram’s retry-after interval",
      evidence:
        "The scheduled retry precedes the provider deadline for the same delivery",
      fix: "Respect retry-after for individual reminders",
      criteria:
        "A simulated Telegram 429 defers only the affected reminder until its retry-after deadline and does not duplicate reminders.",
    },
    {
      code: "lesson-conflict",
      env: "staging",
      resource: "constant-learning",
      type: "application",
      scope: "Lesson answers",
      severity: "warning",
      error: "Concurrent answer submissions conflicted",
      stack:
        "DbUpdateConcurrencyException → AppDbContext.SaveChangesAsync → AnswerSessionService → AnswerSessionController",
      metric: "lesson.answer.conflict_count",
      unit: "conflicts",
      readings: [2, 1, 2],
      age: 128,
      count: 2,
      diagnostic: {
        metric: "lesson.answer.concurrent_writes",
        value: 2,
        limit: 1,
        unit: "writers",
      },
      cause:
        "A duplicate Mini App submission reaches the same session concurrently",
      evidence:
        "Both request spans carry the same card and session identifiers",
      fix: "Exercise concurrent duplicate submissions in the lesson harness",
      criteria:
        "Two simultaneous submissions of one answer produce one result and the same response for both requests.",
    },
  ],
  helios: [
    {
      code: "node-storage",
      env: "production",
      resource: "node-exporter",
      type: "node",
      scope: "K3s storage",
      severity: "critical",
      error: "Node image filesystem nearing capacity",
      stack:
        "node_filesystem_avail_bytes → node-exporter filesystem collector → Alloy scrape → capacity alert",
      metric: "node.filesystem.used_ratio",
      unit: "%",
      readings: [88.7, 89.3, 90.1],
      age: 32,
      count: 5,
      recurring: true,
      diagnostic: {
        metric: "containerd.unreferenced_image_bytes",
        value: 8.7,
        limit: 4,
        unit: "GiB",
      },
      cause:
        "Unreferenced container images consume the single K3s node’s image storage",
      evidence:
        "Unused layer size accounts for the increase while persistent volume usage is stable",
      fix: "Validate image garbage collection thresholds on Helios",
      criteria:
        "Staging a replacement image triggers reclaim below the high watermark and leaves referenced images and persistent volumes intact.",
    },
    {
      code: "remote-write",
      env: "production",
      resource: "grafana-alloy",
      type: "collector",
      scope: "Telemetry export",
      severity: "warning",
      error: "Remote-write queue delayed metrics export",
      stack:
        "prometheus.remote_write → Grafana Cloud gateway HTTP 429 → queue retry with backoff",
      metric: "prometheus.remote_storage.samples_pending",
      unit: "samples",
      readings: [1800, 2060, 1680],
      age: 211,
      count: 2,
      diagnostic: {
        metric: "remote_write.retry_backoff",
        value: 43,
        limit: 30,
        unit: "s",
      },
      cause: "Remote-write throttling delayed delivery of a scrape burst",
      evidence: "HTTP 429 responses precede the rise in buffered samples",
      fix: "Tune Alloy remote-write batching for scrape bursts",
      criteria:
        "A simulated throttle drains within two scrape intervals without losing or duplicating samples.",
    },
    {
      code: "tunnel-reconnect",
      env: "production",
      resource: "cloudflared",
      type: "ingress",
      scope: "Cloudflare tunnel",
      severity: "warning",
      error: "Tunnel connector renegotiated transport",
      stack:
        "cloudflared edge connection → QUIC idle timeout → tunnel reconnect → route registration",
      metric: "cloudflared.tunnel.reconnect_duration",
      unit: "s",
      readings: [7, 9, 8],
      age: 427,
      count: 1,
      diagnostic: {
        metric: "tunnel.quic.handshake_retry_count",
        value: 3,
        limit: 2,
        unit: "attempts",
      },
      cause: "Repeated QUIC handshake timeouts extend tunnel recovery",
      evidence:
        "The connector retries its edge transport while local ingress health stays green",
      fix: "Verify tunnel transport fallback during edge packet loss",
      criteria:
        "A local transport-failure drill restores routing within the recovery target and preserves the existing tunnel identity.",
    },
  ],
};
