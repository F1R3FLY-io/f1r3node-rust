// See rspace++/src/main/scala/state/RSpacePlusPlusStateManager.scala
// See shared/src/main/scala/coop/rchain/state/StateManager.scala
// See rspace++/src/main/scala/state/RSpacePlusPlusStateManagerImpl.scala

use std::sync::Arc;

use crate::rspace::state::rspace_exporter::RSpaceExporter;
use crate::rspace::state::rspace_importer::RSpaceImporter;

#[derive(Clone)]
pub struct RSpaceStateManager {
    pub exporter: Arc<dyn RSpaceExporter>,
    pub importer: Arc<dyn RSpaceImporter>,
}

impl RSpaceStateManager {
    pub fn new(exporter: Arc<dyn RSpaceExporter>, importer: Arc<dyn RSpaceImporter>) -> Self {
        Self { exporter, importer }
    }
}
