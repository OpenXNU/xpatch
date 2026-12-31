use super::{SysOp, UserSysReg};
use arm64::bits::{bit, field};
use arm64::{DecodeError, Encoding, Reg};

const USER_MRS_MSR: Encoding = Encoding::new("1101010100 . 11011 ................");
const MSR_DIT_IMM: Encoding = Encoding::new("11010101000000110100 .... 01011111");
/// Also sets the tags of the memory, see `tagging`.
const DC_GZVA: Encoding = Encoding::new("110101010000101101110100100 .....");
const DC_ZVA: Encoding = Encoding::new("110101010000101101110100001 .....");

/// `svc #0x80`, the only one that macOS uses.
const SVC_DARWIN: u32 = 0xd400_1001;

const SME_MAJOR: Encoding = Encoding::new("1 .. 0000 .........................");
const SME_SVCR_IMM: Encoding = Encoding::new("110101010000001101000 ... 01111111");
const SME_RDSVL: Encoding = Encoding::new("000001001011111101011 ...........");
const SME_SVCR_SYS: Encoding = Encoding::new("1101010100 . 1101101000010010 .....");
const SME_TPIDR2: Encoding = Encoding::new("1101010100 . 1101111010000101 .....");
const APPLE_AMX: Encoding = Encoding::new("0000000000100000000100 ..........");

/// Apple's counter that needs no barrier, `ACNTVCT_EL0` in XNU.
const MRS_ACNTVCT: Encoding = Encoding::new("1101010100 1 11 100 1111 1010 110 .....");

pub fn decode(addr: u64, word: u32) -> Result<Option<SysOp>, DecodeError> {
    if APPLE_AMX.matches(word) {
        return Err(DecodeError::new(addr, word, "Apple AMX instruction is not supported"));
    }
    if SME_MAJOR.matches(word)
        || SME_SVCR_IMM.matches(word)
        || SME_RDSVL.matches(word)
        || SME_SVCR_SYS.matches(word)
        || SME_TPIDR2.matches(word)
    {
        return Err(DecodeError::new(addr, word, "SME instruction is not supported"));
    }
    if word == SVC_DARWIN {
        return Ok(Some(SysOp::Svc));
    }
    if DC_ZVA.matches(word) || DC_GZVA.matches(word) {
        return Ok(Some(SysOp::DcZva { rt: Reg::from_bits(word) }));
    }
    if MSR_DIT_IMM.matches(word) {
        return Ok(Some(SysOp::MsrDitImm { value: bit(word, 8) }));
    }
    if MRS_ACNTVCT.matches(word) {
        let rt = Reg::from_bits(word);
        return Ok(Some(SysOp::Mrs { reg: UserSysReg::CntvctEl0, rt }));
    }
    if USER_MRS_MSR.matches(word) {
        let is_read = bit(word, 21);
        let crn = field(word, 12, 4);
        let crm = field(word, 8, 4);
        let op2 = field(word, 5, 3);
        let rt = Reg::from_bits(word);
        let reg = match (crn, crm, op2, is_read) {
            (4, 2, 0, _) => UserSysReg::Nzcv,
            (4, 4, 0, _) => UserSysReg::Fpcr,
            (4, 4, 1, _) => UserSysReg::Fpsr,
            (4, 2, 5, _) => UserSysReg::Dit,
            (0, 0, 7, true) => UserSysReg::DczidEl0,
            (0, 0, 1, true) => UserSysReg::CtrEl0,
            (14, 0, 0, true) => UserSysReg::CntfrqEl0,
            (14, 0, 2, true) => UserSysReg::CntvctEl0,
            (13, 0, 2, _) => UserSysReg::TpidrEl0,
            (13, 0, 3, true) => UserSysReg::TpidrroEl0,
            _ => return Ok(None),
        };
        let op = if is_read { SysOp::Mrs { reg, rt } } else { SysOp::Msr { reg, rt } };
        return Ok(Some(op));
    }
    Ok(None)
}
