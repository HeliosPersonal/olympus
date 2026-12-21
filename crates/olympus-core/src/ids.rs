pub use olympus_domain::ids::*;
use uuid::Uuid;
pub fn new_id() -> Uuid {
    Uuid::now_v7()
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_uuid_v7() {
        let mut previous = new_id();
        assert_eq!(previous.get_version_num(), 7);
        for _ in 0..1000 {
            std::thread::sleep(std::time::Duration::from_millis(1));
            let next = new_id();
            assert_eq!(next.get_version_num(), 7);
            assert!(next > previous);
            previous = next;
        }
    }
}
