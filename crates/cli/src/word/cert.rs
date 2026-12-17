//! The certificate of the Word service: made on this machine, for `localhost` only, unable to sign others.

use chrono::{DateTime, Datelike, Duration, Utc};
use rcgen::{
    CertificateParams, DistinguishedName, DnType, ExtendedKeyUsagePurpose, IsCa, KeyPair, KeyUsagePurpose,
    PublicKeyData,
};
use x509_parser::prelude::{FromDer, X509Certificate};

/// How long a new certificate is valid.
const VALID_DAYS: i64 = 730;
/// A certificate with fewer days left is replaced when the Word pane is turned on.
const RENEW_DAYS: i64 = 30;
/// The name that Windows shows when it asks about the certificate.
const NAME: &str = "Merlit Word pane (localhost)";

/// A certificate without its key: the PEM text and the bytes in it.
#[derive(Debug, Clone, PartialEq)]
pub struct Cert {
    pub pem: String,
    pub der: Vec<u8>,
}

/// A new certificate and its private key (PEM).
pub fn make(now: DateTime<Utc>) -> Result<(Cert, String), String> {
    let failed = |e: rcgen::Error| format!("cannot make the certificate: {e}");
    let mut params = CertificateParams::new(vec!["localhost".into()]).map_err(failed)?;
    params.distinguished_name = DistinguishedName::new();
    params.distinguished_name.push(DnType::CommonName, NAME);
    params.is_ca = IsCa::ExplicitNoCa;
    params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    let day = |d: DateTime<Utc>| rcgen::date_time_ymd(d.year(), d.month() as u8, d.day() as u8);
    // from the day before: a clock can be a little off
    params.not_before = day(now - Duration::days(1));
    params.not_after = day(now + Duration::days(VALID_DAYS));
    let key = KeyPair::generate().map_err(failed)?;
    let made = params.self_signed(&key).map_err(failed)?;
    let cert = read(&made.pem()).pop().ok_or("cannot read back the certificate")?;
    Ok((cert, key.serialize_pem()))
}

/// The certificates of a PEM text; what cannot be read is left out.
pub fn read(text: &str) -> Vec<Cert> {
    const BEGIN: &str = "-----BEGIN CERTIFICATE-----";
    const END: &str = "-----END CERTIFICATE-----";
    let read = |block: &str| {
        let pem = format!("{}\n", &block[block.find(BEGIN)?..]);
        let der = x509_parser::pem::parse_x509_pem(pem.as_bytes()).ok()?.1.contents;
        X509Certificate::from_der(&der).ok()?;
        Some(Cert { pem, der })
    };
    text.split_inclusive(END).filter_map(read).collect()
}

/// The end of its validity.
pub fn expires(cert: &Cert) -> Option<DateTime<Utc>> {
    let (_, parsed) = X509Certificate::from_der(&cert.der).ok()?;
    DateTime::from_timestamp(parsed.validity().not_after.timestamp(), 0)
}

/// Is it close to its end, or past it?
pub fn ends_soon(cert: &Cert, now: DateTime<Utc>) -> bool {
    expires(cert).is_none_or(|end| end <= now + Duration::days(RENEW_DAYS))
}

/// Is this the key of the certificate, and is it valid for some time still?
pub fn usable(cert: &Cert, key: &str, now: DateTime<Utc>) -> bool {
    let Ok((_, parsed)) = X509Certificate::from_der(&cert.der) else { return false };
    let its_key = KeyPair::from_pem(key).is_ok_and(|k| k.subject_public_key_info() == parsed.public_key().raw);
    its_key && !ends_soon(cert, now)
}

#[cfg(test)]
mod tests {
    use super::*;
    use x509_parser::prelude::GeneralName;

    #[test]
    fn it_is_for_localhost_only_and_cannot_sign_others() {
        let (cert, _) = make(Utc::now()).unwrap();
        let (_, parsed) = X509Certificate::from_der(&cert.der).unwrap();
        let names = &parsed.subject_alternative_name().unwrap().unwrap().value.general_names;
        assert_eq!(names, &[GeneralName::DNSName("localhost")]);
        assert!(!parsed.basic_constraints().unwrap().unwrap().value.ca);
        let usage = parsed.key_usage().unwrap().unwrap().value;
        assert!(usage.digital_signature() && !usage.key_cert_sign() && !usage.crl_sign());
        let extended = parsed.extended_key_usage().unwrap().unwrap().value;
        assert!(extended.server_auth && !extended.any && !extended.client_auth && !extended.code_signing);
    }

    #[test]
    fn it_is_usable_with_its_own_key_until_close_to_its_end() {
        let now = Utc::now();
        let ((cert, key), (other, other_key)) = (make(now).unwrap(), make(now).unwrap());
        assert!(usable(&cert, &key, now));
        assert!(!usable(&cert, &other_key, now) && !usable(&cert, "", now));
        assert!(!usable(&cert, &key, now + Duration::days(VALID_DAYS - RENEW_DAYS + 1)));

        let broken = "-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n";
        assert_eq!(read(&format!("{}junk\n{broken}{}", cert.pem, other.pem)), [cert, other]);
    }
}
