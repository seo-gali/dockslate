use super::*;

pub(super) fn yaml_document(source: &[u8]) -> Result<yaml_rust2::Yaml, String> {
    use yaml_rust2::parser::{Event, Parser};
    let source = std::str::from_utf8(source).map_err(|_| "UTF-8 Compose 파일을 선택하세요.")?;
    let mut parser = Parser::new_from_str(source);
    let mut anchors = std::collections::HashMap::<usize, usize>::new();
    let mut stack = vec![(0, 0usize)];
    for _ in 0..100_000 {
        let (event, _) = parser
            .next_token()
            .map_err(|_| "Compose YAML 문법을 확인하세요.")?;
        let (anchor, weight) = match event {
            Event::SequenceStart(anchor, _) | Event::MappingStart(anchor, _) => {
                if stack.len() >= 64 {
                    return Err("Compose YAML 중첩 한도(64)를 초과했습니다.".into());
                }
                stack.push((anchor, 128));
                continue;
            }
            Event::SequenceEnd | Event::MappingEnd => {
                stack.pop().ok_or("Compose YAML 구성을 확인하세요.")?
            }
            Event::Scalar(ref value, _, anchor, _) => (anchor, value.len() + 128),
            Event::Alias(anchor) => (
                0,
                *anchors
                    .get(&anchor)
                    .ok_or("Compose YAML 별칭을 확인하세요.")?,
            ),
            Event::StreamEnd => {
                let mut documents = yaml_rust2::YamlLoader::load_from_str(source)
                    .map_err(|_| "Compose YAML 문법을 확인하세요.")?;
                if documents.len() != 1 || !documents[0].is_hash() {
                    return Err("Compose 파일에는 하나의 설정 객체가 필요합니다.".into());
                }
                return Ok(documents.remove(0));
            }
            _ => continue,
        };
        if anchor != 0 {
            anchors.insert(anchor, weight);
        }
        let parent = stack.last_mut().ok_or("Compose YAML 구성을 확인하세요.")?;
        parent.1 = parent
            .1
            .checked_add(weight)
            .filter(|size| *size <= 8 * 1024 * 1024)
            .ok_or("Compose YAML 별칭 확장 한도를 초과했습니다.")?;
    }
    Err("Compose YAML 항목 한도(100,000)를 초과했습니다.".into())
}
pub(super) fn yaml_value<'a>(value: &'a yaml_rust2::Yaml, key: &str) -> Option<&'a yaml_rust2::Yaml> {
    use yaml_rust2::Yaml;
    if let Some(values) = value.as_vec() {
        return values.iter().find_map(|value| yaml_value(value, key));
    }
    let map = value.as_hash()?;
    map.get(&Yaml::String(key.into())).or_else(|| {
        map.get(&Yaml::String("<<".into()))
            .and_then(|value| yaml_value(value, key))
    })
}
pub(super) fn profile_names(document: &yaml_rust2::Yaml) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let mut pending = Vec::from_iter(yaml_value(document, "services"));
    while let Some(group) = pending.pop() {
        if let Some(list) = group.as_vec() {
            pending.extend(list);
        }
        for (key, service) in group.as_hash().into_iter().flatten() {
            if key.as_str() == Some("<<") {
                pending.push(service);
            } else if let Some(profiles) = yaml_value(service, "profiles").and_then(|v| v.as_vec()) {
                for name in profiles.iter().filter_map(|v| v.as_str()).filter(|v| valid_name(v)) {
                    names.insert(name.to_owned());
                }
            }
        }
    }
    names
}
pub(super) fn source_safe(source: &[u8], root: &Path) -> Result<(bool, Vec<File>), String> {
    use yaml_rust2::Yaml;
    let document = yaml_document(source)?;
    for key in ["include", "secrets", "configs"] {
        if yaml_value(&document, key).is_some_and(|value| !value.is_null()) {
            return Err(format!(
                "Compose의 {key} 파일 참조는 아직 지원하지 않습니다. 해당 참조는 읽지 않았습니다."
            ));
        }
    }
    let mut pins = Vec::new();
    let mut services = vec![yaml_value(&document, "services").ok_or("Compose 서비스가 없습니다.")?];
    while let Some(group) = services.pop() {
        if let Some(values) = group.as_vec() {
            services.extend(values);
            continue;
        }
        for (name, service) in group.as_hash().ok_or("Compose 서비스 형식을 확인하세요.")?
        {
            if name.as_str() == Some("<<") {
                services.push(service);
                continue;
            }
            for key in ["extends", "credential_spec"] {
                if yaml_value(service, key).is_some_and(|value| !value.is_null()) {
                    return Err(format!("서비스의 {key} 참조는 아직 지원하지 않습니다. 해당 참조는 읽지 않았습니다."));
                }
            }
            for key in ["env_file", "label_file"] {
                let Some(value) = yaml_value(service, key) else {
                    continue;
                };
                let files = value
                    .as_vec()
                    .map(Vec::as_slice)
                    .unwrap_or(std::slice::from_ref(value));
                for file in files {
                    let path = file
                        .as_str()
                        .or_else(|| yaml_value(file, "path").and_then(Yaml::as_str))
                        .ok_or_else(|| format!("{key} 경로를 확인하세요."))?;
                    if path.contains('$') {
                        return Err(format!("{key}의 파일 경로에는 변수를 사용할 수 없습니다. 환경 변수 값의 치환은 지원합니다."));
                    }
                    let file = relative(root, path)?;
                    let metadata =
                        fs::metadata(&file).map_err(|_| "참조 파일 정보를 읽을 수 없습니다.")?;
                    if !metadata.is_file() || metadata.len() > FILE_LIMIT {
                        return Err("참조 설정 파일은 1 MiB 이하의 일반 파일이어야 합니다.".into());
                    }
                    pins.push(pin(&file, false)?);
                }
            }
        }
    }
    Ok((
        yaml_value(&document, "name").is_some_and(|value| !value.is_null()),
        pins,
    ))
}
