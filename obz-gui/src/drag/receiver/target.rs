//! Test-only STA recipient. It never registers a drop window or asks the
//! desktop for input. The receiver reads the files after Drop has returned.
use super::file_format;
use std::{cell::Cell, rc::Rc};
use windows::{
    core::{implement, Interface, Ref, Result},
    Win32::{
        Foundation::{E_POINTER, POINTL, S_OK},
        System::{
            Com::IDataObject,
            Ole::{IDropTarget, IDropTarget_Impl, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE},
            SystemServices::MODIFIERKEYS_FLAGS,
        },
        UI::Shell::IDataObjectAsyncCapability,
    },
};

pub(super) type Delivery = Rc<Cell<Option<(IDataObject, IDataObjectAsyncCapability)>>>;

pub(super) fn recipient() -> (IDropTarget, Delivery) {
    let delivery = Delivery::default();
    let target = Target {
        entered: Cell::new(false),
        delivery: delivery.clone(),
    };
    (target.into(), delivery)
}

#[implement(IDropTarget)]
struct Target {
    entered: Cell<bool>,
    delivery: Delivery,
}

#[allow(non_snake_case)]
impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        data: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        self.entered.set(false);
        let effect = unsafe { effect.as_mut() }.ok_or(E_POINTER)?;
        let allowed = std::mem::replace(effect, DROPEFFECT_NONE);
        let data = data.ok()?;
        if allowed.contains(DROPEFFECT_COPY) && unsafe { data.QueryGetData(&file_format()) } == S_OK
        {
            self.entered.set(true);
            *effect = DROPEFFECT_COPY;
        }
        Ok(())
    }

    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, _: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        let effect = unsafe { effect.as_mut() }.ok_or(E_POINTER)?;
        let allowed = std::mem::replace(effect, DROPEFFECT_NONE);
        if self.entered.get() && allowed.contains(DROPEFFECT_COPY) {
            *effect = DROPEFFECT_COPY;
        }
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        self.entered.set(false);
        Ok(())
    }

    fn Drop(
        &self,
        data: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let effect = unsafe { effect.as_mut() }.ok_or(E_POINTER)?;
        let allowed = std::mem::replace(effect, DROPEFFECT_NONE);
        if self.entered.replace(false) && allowed.contains(DROPEFFECT_COPY) {
            let data = data.ok()?;
            let operation = data.cast::<IDataObjectAsyncCapability>()?;
            unsafe { operation.StartOperation(None)? };
            self.delivery.set(Some((data.clone(), operation)));
            *effect = DROPEFFECT_COPY;
        }
        Ok(())
    }
}
