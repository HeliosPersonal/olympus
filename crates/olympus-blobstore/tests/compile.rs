use olympus_app::artifacts::store::ArtifactStore;
use olympus_blobstore::PvcStore;

#[test]
fn pvc_store_implements_application_port() {
    fn store<T: ArtifactStore>() {}
    store::<PvcStore>();
}
