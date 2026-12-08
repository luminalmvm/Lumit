use sha2::{Digest, Sha256};

const STRETCH: u32 = 600_000;

#[must_use]
pub fn stretch_password(email: String, password: String) -> String {
    let salt = Sha256::digest(format!("lumit-cloud/v1/{email}"));
    let key = pbkdf2::pbkdf2_hmac_array::<Sha256, 32>(password.as_bytes(), &salt, STRETCH);
    key.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::stretch_password;

    #[test]
    fn stretches_to_the_key_accounts_were_made_with() {
        assert_eq!(
            stretch_password(
                "someone@example.com".into(),
                "correct horse battery staple".into()
            ),
            "c5da7115e095e2e406a4b5f8986109be3f6d857e104557b33b9a70a82f1d5eab"
        );
        assert_eq!(
            stretch_password(
                "mia@example.org".into(),
                "p\u{e4}ssw\u{f6}rd \u{2713} \u{65e5}\u{672c}".into()
            ),
            "e5cc559affb7ce063d56c76c8db37421c2b9a06200465d29e256126be748c2c4"
        );
    }
}
