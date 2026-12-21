use olympus_domain::workflow::request_key::{RequestKey, RequestKeyError};

#[test]
fn request_key_boundaries() {
    for value in ["a", "A0._:-", &"a".repeat(128)] {
        let _: Result<RequestKey, RequestKeyError> = RequestKey::try_from(value);
        assert!(RequestKey::try_from(value).is_ok());
        assert!(RequestKey::try_from(value.to_owned()).is_ok());
    }
    for value in ["", "a b", "é", &"a".repeat(129)] {
        assert!(RequestKey::try_from(value).is_err());
        assert!(RequestKey::try_from(value.to_owned()).is_err());
        assert!(matches!(
            RequestKey::try_from(value),
            Err(RequestKeyError::Invalid)
        ));
        assert!(matches!(
            RequestKey::try_from(value.to_owned()),
            Err(RequestKeyError::Invalid)
        ));
    }
}
