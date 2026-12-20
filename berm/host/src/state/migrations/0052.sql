-- Every service's meters from a day on.
CREATE INDEX idx_service_meters_by_day ON service_meters (day);
-- Replays up to a call the fleet stored.
CREATE INDEX idx_service_replays_call ON service_replays (call);
-- Logs of given calls in a scope, across its services.
CREATE INDEX idx_service_logs_scope_call ON service_logs (scope, call);
-- Caller files with a report pending.
CREATE INDEX idx_caller_files_pending ON caller_files (pending) WHERE pending > 0;
