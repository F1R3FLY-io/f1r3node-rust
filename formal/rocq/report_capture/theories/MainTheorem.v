From ReportCapture Require Import Capture.

Definition replay_outcome_independent_of_logger := @capture_preserves_outcome.
Definition verdict_independent_of_capture := @capture_preserves_verdict.
Definition captured_report_is_replay_trace := @captured_report_is_trace.
Definition used_report_post_state_is_block_post_state := @submitted_post_is_claimed.
Definition used_report_comes_from_accepted_attempt := @report_from_accepted_attempt.

