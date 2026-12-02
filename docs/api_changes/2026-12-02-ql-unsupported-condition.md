# S3A-QL: Core SIFT Refuses Unsupported `WHERE` Conditions (`unsupported_condition`)

- Added `QlError::UnsupportedCondition { domain: &'static str, condition: &'static str }` (`code() == "unsupported_condition"`).
- `S3AQLEngine::execute_sift` now refuses any `WHERE` condition not handled by the targeted core domain before opening the archive:
  - `TELEMETRY` accepts `TIME`, `SENSOR_ID`, and `METRIC_ID`.
  - `EMBEDDINGS` accepts `TIME`, `SIMILARITY`, and `COMPOSE`.
- Who is affected: external callers that previously passed an unhandled condition (such as `ACTOR_ID` on `TELEMETRY` or `SENSOR_ID` on `EMBEDDINGS`) now receive `QlError::UnsupportedCondition` instead of an unfiltered or empty result. Pack domains (`KINEMATICS`, `GIS_MESH`, `DA_COMMITMENTS`, `HUMAN_LRS`, `AI_TRACES`, `ACADEMIC_PAPERS`, `LEARNING_ACTIVITIES`) continue to receive their full condition list unchanged.
