use super::{Value, Vm};
use crate::pdfmark::DeviceUuid;

pub(super) const READ_ONLY: &str = "PostScript invalidaccess: currentpagedevice is read-only";
pub(super) const NO_ENUMERATION: &str = "PostScript currentpagedevice enumeration is unsupported";

enum UuidKey {
    Document,
    Instance,
}

impl UuidKey {
    fn parse(name: &str) -> Option<Self> {
        match name {
            "DocumentUUID" => Some(Self::Document),
            "InstanceUUID" => Some(Self::Instance),
            _ => None,
        }
    }
}

type Uuids = [Value; 2];

pub(super) struct PageDevice {
    // Ghostscript exposes the original strings through device dictionaries.
    // The exported document ID captures the bytes at setpagedevice instead.
    uuids: Uuids,
    snapshots: Vec<Uuids>,
    pending_document_uuid: Option<DeviceUuid>,
}

impl PageDevice {
    pub(super) fn new(empty_string: Value) -> Self {
        Self {
            uuids: [empty_string.clone(), empty_string],
            snapshots: Vec::new(),
            pending_document_uuid: None,
        }
    }

    pub(super) fn get(&self, snapshot: usize, name: &str) -> Result<&Value, String> {
        let key = UuidKey::parse(name)
            .ok_or_else(|| format!("unsupported PostScript currentpagedevice key /{name}"))?;
        Ok(&self.snapshots[snapshot][key as usize])
    }

    pub(super) fn snapshot_count(&self) -> usize {
        self.snapshots.len()
    }

    pub(super) fn restore_snapshots(&mut self, count: usize) {
        self.snapshots.truncate(count);
    }
}

impl Vm {
    pub(crate) fn take_document_uuid(&mut self) -> Option<DeviceUuid> {
        self.page_device.pending_document_uuid.take()
    }

    pub(super) fn current_page_device(&mut self) -> Result<(), String> {
        if self.pdf_marks.is_none() {
            return Err("PostScript currentpagedevice requires native document transport".into());
        }
        self.charge(size_of::<Uuids>() * 2)?;
        self.push(Value::PageDevice(self.page_device.snapshot_count()))?;
        self.page_device
            .snapshots
            .push(self.page_device.uuids.clone());
        Ok(())
    }

    pub(super) fn set_page_device(&mut self) -> Result<(), String> {
        if self.pdf_marks.is_none() || self.pdf_mark_page_active() || self.showpages() != 0 {
            return Err(
                "PostScript setpagedevice requires setup before the first native page".into(),
            );
        }
        if self.saves.iter().any(Option::is_some) || !self.graphics.permits_device_setup() {
            return Err(
                "PostScript setpagedevice requires initial graphics state without save or paint"
                    .into(),
            );
        }
        let Value::Dict(id) = self.pop()? else {
            return Err("PostScript setpagedevice requires a dictionary".into());
        };
        let fields = &self.dictionaries[id].value;
        if fields.is_empty() {
            return Err("PostScript setpagedevice requires /DocumentUUID or /InstanceUUID".into());
        }
        let mut uuids = self.page_device.uuids.clone();
        let mut document = None;
        let mut bytes = 0;
        for (name, value) in fields {
            let key = UuidKey::parse(name)
                .ok_or_else(|| format!("unsupported PostScript setpagedevice key /{name}"))?;
            let Value::String(id, start, len) = *value else {
                return Err(format!(
                    "PostScript setpagedevice /{name} requires a byte string"
                ));
            };
            let uuid = DeviceUuid::from_bytes(&self.strings[id].value[start..start + len])
                .map_err(|error| format!("PostScript setpagedevice /{name}: {error}"))?;
            bytes += len;
            if matches!(key, UuidKey::Document) {
                document = Some(uuid);
            }
            uuids[key as usize] = value.clone();
        }
        self.charge(bytes)?;
        self.page_device.uuids = uuids;
        if let Some(uuid) = document {
            self.page_device.pending_document_uuid = Some(uuid);
        }
        Ok(())
    }
}
