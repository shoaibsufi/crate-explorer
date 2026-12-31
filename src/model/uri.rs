//! Recognising identifiers: which scheme a URI belongs to and what it stands for.

/// The groups that contextual things and identifiers are sorted into. Each one has its own part
/// of the sky.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Sky {
    People,
    Organisations,
    Publications,
    Licences,
    Software,
    Standards,
    Activity,
    Parameters,
    Places,
    Web,
    Other,
}

impl Sky {
    pub const ALL: [Sky; 11] = [
        Sky::People,
        Sky::Organisations,
        Sky::Publications,
        Sky::Licences,
        Sky::Software,
        Sky::Standards,
        Sky::Activity,
        Sky::Parameters,
        Sky::Places,
        Sky::Web,
        Sky::Other,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Sky::People => "People",
            Sky::Organisations => "Organisations",
            Sky::Publications => "Publications",
            Sky::Licences => "Licences",
            Sky::Software => "Software",
            Sky::Standards => "Standards and terms",
            Sky::Activity => "Activity",
            Sky::Parameters => "Parameters",
            Sky::Places => "Places and events",
            Sky::Web => "Web pages",
            Sky::Other => "Other",
        }
    }

    pub fn one(self) -> &'static str {
        match self {
            Sky::People => "Person",
            Sky::Organisations => "Organisation",
            Sky::Publications => "Publication",
            Sky::Licences => "Licence",
            Sky::Software => "Software",
            Sky::Standards => "Standard or term",
            Sky::Activity => "Activity",
            Sky::Parameters => "Parameter",
            Sky::Places => "Place or event",
            Sky::Web => "Web page",
            Sky::Other => "Other",
        }
    }
}

/// True for `https://…`, `doi:…`, `urn:…` and other absolute URIs.
pub fn is_absolute(id: &str) -> bool {
    let Some((scheme, rest)) = id.split_once(':') else { return false };
    scheme.len() > 1
        && !rest.is_empty()
        && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        && !id.contains(char::is_whitespace)
}

/// True if this is safe to hand to a web browser.
pub fn is_web(id: &str) -> bool {
    let lower = id.get(..8).unwrap_or(id).to_ascii_lowercase();
    (lower.starts_with("https://") || lower.starts_with("http://"))
        && !id.contains(|c: char| c.is_whitespace() || c.is_control())
}

pub fn host(id: &str) -> Option<&str> {
    let rest = id.split_once("://")?.1;
    let host = rest.split(['/', '?', '#']).next()?;
    let host = host.rsplit('@').next()?.split(':').next()?;
    (!host.is_empty()).then(|| host.strip_prefix("www.").unwrap_or(host))
}

/// The form used to decide whether two URIs are the same thing. `http` and `https`, `www.` and a
/// final slash make no difference, and DOIs ignore upper and lower case.
pub fn same_key(uri: &str) -> String {
    let uri = uri.trim();
    let bare = uri
        .strip_prefix("https://")
        .or_else(|| uri.strip_prefix("http://"))
        .map(|r| r.strip_prefix("www.").unwrap_or(r))
        .unwrap_or(uri)
        .trim_end_matches('/');
    let bare =
        bare.strip_prefix("dx.doi.org/").map(|d| format!("doi.org/{d}")).unwrap_or_else(|| {
            bare.strip_prefix("doi:")
                .map(|d| format!("doi.org/{d}"))
                .unwrap_or_else(|| bare.to_string())
        });
    if bare.starts_with("doi.org/") {
        return bare.to_lowercase();
    }
    match bare.split_once('/') {
        Some((host, path)) => format!("{}/{path}", host.to_lowercase()),
        None => bare.to_lowercase(),
    }
}

/// The name people use for this kind of identifier, for example `ORCID`.
pub fn scheme(uri: &str) -> Option<&'static str> {
    if uri.starts_with("doi:") {
        return Some("DOI");
    }
    if uri.starts_with("urn:uuid:") {
        return Some("UUID");
    }
    if uri.starts_with("swh:") {
        return Some("SWHID");
    }
    if uri.starts_with("arcp:") {
        return Some("ARCP");
    }
    let path = uri.split_once("://")?.1;
    Some(match host(uri)? {
        "orcid.org" => "ORCID",
        "ror.org" => "ROR",
        "doi.org" | "dx.doi.org" => "DOI",
        "isni.org" => "ISNI",
        "spdx.org" => "SPDX licence",
        "creativecommons.org" => "Creative Commons",
        "opensource.org" => "OSI licence",
        "nationalarchives.gov.uk" if path.contains("PRONOM") => "PRONOM format",
        "wikidata.org" => "Wikidata",
        "handle.net" | "hdl.handle.net" => "Handle",
        "n2t.net" | "arks.org" => "ARK",
        "identifiers.org" => "Identifiers.org",
        "edamontology.org" => "EDAM",
        "purl.obolibrary.org" => "OBO term",
        "schema.org" => "Schema.org",
        "bioschemas.org" => "Bioschemas",
        "w3id.org" => "W3ID",
        "purl.org" => "PURL",
        "github.com" | "raw.githubusercontent.com" => "GitHub",
        "gitlab.com" => "GitLab",
        "zenodo.org" => "Zenodo",
        "workflowhub.eu" | "about.workflowhub.eu" => "WorkflowHub",
        "bio.tools" => "bio.tools",
        "geonames.org" | "sws.geonames.org" => "GeoNames",
        "archive.softwareheritage.org" => "Software Heritage",
        _ => return None,
    })
}

/// Which part of the sky a thing belongs to, judged first by its `@type` and then by its URI.
pub fn sky_for(types: &[String], id: &str) -> Sky {
    let mut fallback = None;
    for t in types {
        // Types can have a prefix, such as `prov:Agent` or `rdf:Property`.
        let short = t.rsplit([':', '/', '#']).next().unwrap_or(t);
        let found = match short {
            "Person" | "ContactPoint" | "Patient" | "Agent" => Sky::People,
            "Organization"
            | "Organisation"
            | "Project"
            | "ResearchProject"
            | "FundingAgency"
            | "Grant"
            | "MonetaryGrant"
            | "FundingScheme"
            | "Consortium"
            | "Corporation"
            | "CollegeOrUniversity"
            | "EducationalOrganization"
            | "ResearchOrganization" => Sky::Organisations,
            "ScholarlyArticle" | "Article" | "Book" | "Chapter" | "Thesis" | "TechArticle"
            | "Report" | "PublicationIssue" | "PublicationVolume" | "Periodical" => {
                Sky::Publications
            }
            "SoftwareApplication"
            | "SoftwareSourceCode"
            | "ComputerLanguage"
            | "ContainerImage"
            | "WebApplication"
            | "ComputationalWorkflow"
            | "WebAPI"
            | "TestSuite"
            | "TestInstance"
            | "TestDefinition"
            | "TestService"
            | "IndividualProduct"
            | "Product"
            | "HowTo"
            | "HowToStep" => Sky::Software,
            "FormalParameter"
            | "PropertyValue"
            | "PropertyValueSpecification"
            | "ParameterConnection"
            | "QuantitativeValue" => Sky::Parameters,
            "Place" | "GeoCoordinates" | "GeoShape" | "Geometry" | "Country" | "City" | "Event"
            | "Landform" | "AdministrativeArea" => Sky::Places,
            "DefinedTerm" | "DefinedTermSet" | "Profile" | "ResourceDescriptor"
            | "ResourceRole" | "Property" | "Class" | "Standard" | "Language" => Sky::Standards,
            s if s.ends_with("Action") => Sky::Activity,
            _ => {
                fallback = Some(());
                continue;
            }
        };
        return found;
    }
    let by_host = match host(id) {
        Some("orcid.org") => Sky::People,
        Some("ror.org" | "grid.ac" | "isni.org") => Sky::Organisations,
        Some("doi.org" | "dx.doi.org" | "arxiv.org" | "pubmed.ncbi.nlm.nih.gov") => {
            Sky::Publications
        }
        Some(
            "spdx.org"
            | "creativecommons.org"
            | "opensource.org"
            | "choosealicense.com"
            | "opendatacommons.org",
        ) => Sky::Licences,
        Some("gnu.org") if id.contains("licens") => Sky::Licences,
        Some("apache.org") if id.contains("licens") || id.contains("LICENSE") => Sky::Licences,
        Some(
            "nationalarchives.gov.uk"
            | "w3id.org"
            | "schema.org"
            | "purl.org"
            | "bioschemas.org"
            | "edamontology.org"
            | "purl.obolibrary.org"
            | "w3.org"
            | "iana.org"
            | "identifiers.org",
        ) => Sky::Standards,
        Some(
            "github.com"
            | "gitlab.com"
            | "bitbucket.org"
            | "pypi.org"
            | "hub.docker.com"
            | "quay.io"
            | "bio.tools"
            | "archive.softwareheritage.org"
            | "cran.r-project.org"
            | "bioconductor.org"
            | "anaconda.org"
            | "docker.io"
            | "depot.galaxyproject.org",
        ) => Sky::Software,
        Some(h) if h.ends_with("geonames.org") => Sky::Places,
        Some(_) => Sky::Web,
        None if id.starts_with("doi:") => Sky::Publications,
        None if id.starts_with("swh:") => Sky::Software,
        None => Sky::Other,
    };
    // A described thing with a type we do not know is not just "a web page".
    if by_host == Sky::Web && fallback.is_some() && !types.iter().any(|t| t.contains("Web")) {
        return Sky::Other;
    }
    by_host
}

/// A short label for a URI that has no name of its own.
pub fn short_label(uri: &str) -> String {
    if let Some(address) = uri.strip_prefix("mailto:") {
        return address.to_string();
    }
    let key = same_key(uri);
    match scheme(uri) {
        Some(s @ ("ORCID" | "ROR" | "DOI")) => {
            let tail = key.split_once('/').map(|(_, t)| t).unwrap_or(&key);
            format!("{s} {tail}")
        }
        Some("SPDX licence") => last_segment(uri).trim_end_matches(".html").to_string(),
        Some("Creative Commons") => {
            let mut parts = key.split('/').skip(2);
            match (parts.next(), parts.next()) {
                (Some("zero"), v) => format!("CC0 {}", v.unwrap_or("")).trim().to_string(),
                (Some(kind), Some(v)) => format!("CC {} {v}", kind.to_uppercase()),
                (Some(kind), None) => format!("CC {}", kind.to_uppercase()),
                _ => key,
            }
        }
        Some("GitHub") => key.split('/').skip(1).take(2).collect::<Vec<_>>().join("/"),
        _ => {
            let tail = last_segment(uri);
            if tail.is_empty() || tail.len() < 3 { key } else { tail.to_string() }
        }
    }
}

/// The part after the last `/`, ignoring a final slash.
pub fn last_segment(id: &str) -> &str {
    let id = id.trim_end_matches('/');
    id.rsplit('/').next().unwrap_or(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_doi_or_orcid_is_one_thing() {
        assert_eq!(
            same_key("https://doi.org/10.3233/DS-210053"),
            same_key("doi:10.3233/ds-210053")
        );
        assert_eq!(
            same_key("http://orcid.org/0000-0002-1825-0097"),
            same_key("https://orcid.org/0000-0002-1825-0097/")
        );
        assert_ne!(same_key("https://example.org/A"), same_key("https://example.org/a"));
    }

    #[test]
    fn kinds_and_labels() {
        assert_eq!(sky_for(&[], "https://orcid.org/0000-0002-1825-0097"), Sky::People);
        assert_eq!(sky_for(&["CreateAction".into()], "#run"), Sky::Activity);
        assert_eq!(
            sky_for(&["CreativeWork".into()], "https://spdx.org/licenses/MIT"),
            Sky::Licences
        );
        assert_eq!(
            short_label("https://creativecommons.org/licenses/by-nc-sa/3.0/au/"),
            "CC BY-NC-SA 3.0"
        );
        assert_eq!(short_label("https://spdx.org/licenses/MIT.html"), "MIT");
        assert_eq!(
            short_label("https://orcid.org/0000-0002-1825-0097"),
            "ORCID 0000-0002-1825-0097"
        );
    }

    #[test]
    fn only_web_addresses_can_be_opened() {
        assert!(is_web("https://example.org/a"));
        assert!(!is_web("file:///etc/passwd"));
        assert!(!is_web("javascript:alert(1)"));
        assert!(is_absolute("urn:uuid:1234"));
        assert!(!is_absolute("data/file.csv"));
        assert!(!is_absolute("notes: final.txt"));
    }
}
