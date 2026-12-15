//! The ten K&H payment lifecycle states.

use std::fmt;

/// A K&H payment lifecycle state (eAPI v1.0 `paymentStatus`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PaymentStatus {
    /// 1 – created by `payment/init`.
    Initiated,
    /// 2 – the payer is on the gateway page.
    InProgress,
    /// 3 – cancelled by the payer.
    Cancelled,
    /// 4 – authorized, waiting for `payment/close`.
    Confirmed,
    /// 5 – reversed before settlement.
    Reversed,
    /// 6 – declined.
    Denied,
    /// 7 – queued for settlement.
    WaitingForSettlement,
    /// 8 – settled.
    Settled,
    /// 9 – refund requested.
    RefundProcessing,
    /// 10 – refunded.
    Returned,
}

impl PaymentStatus {
    /// All ten states in lifecycle order.
    pub const ALL: [Self; 10] = [
        Self::Initiated,
        Self::InProgress,
        Self::Cancelled,
        Self::Confirmed,
        Self::Reversed,
        Self::Denied,
        Self::WaitingForSettlement,
        Self::Settled,
        Self::RefundProcessing,
        Self::Returned,
    ];

    /// The state for a numeric `paymentStatus`, or `None` for an unknown value.
    #[must_use]
    pub fn from_code(code: u32) -> Option<Self> {
        let index = usize::try_from(code).ok()?.checked_sub(1)?;
        Self::ALL.get(index).copied()
    }

    /// The numeric `paymentStatus` (1–10).
    #[must_use]
    pub fn code(self) -> u32 {
        Self::ALL.iter().position(|s| *s == self).map_or(0, |i| i as u32 + 1)
    }

    /// The English label from the specification.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Initiated => "Payment initiated",
            Self::InProgress => "Payment in progress",
            Self::Cancelled => "Payment cancelled",
            Self::Confirmed => "Payment confirmed",
            Self::Reversed => "Payment reversed",
            Self::Denied => "Payment denied",
            Self::WaitingForSettlement => "Waiting for settlement",
            Self::Settled => "Payment settled",
            Self::RefundProcessing => "Refund processing",
            Self::Returned => "Payment returned",
        }
    }

    /// Authorized: confirmed, waiting for settlement or settled (4, 7, 8).
    #[must_use]
    pub fn is_paid(self) -> bool {
        matches!(self, Self::Confirmed | Self::WaitingForSettlement | Self::Settled)
    }

    /// Ended without money moving: cancelled, reversed or denied (3, 5, 6).
    #[must_use]
    pub fn is_failed(self) -> bool {
        matches!(self, Self::Cancelled | Self::Reversed | Self::Denied)
    }

    /// Still waiting for the payer or the gateway (including an in-flight refund: 1, 2, 9).
    #[must_use]
    pub fn is_pending(self) -> bool {
        matches!(self, Self::Initiated | Self::InProgress | Self::RefundProcessing)
    }

    /// Completed refund (10). State 9 (`RefundProcessing`) is still pending and may revert to `Settled`.
    #[must_use]
    pub fn is_refunded(self) -> bool {
        self == Self::Returned
    }

    /// `payment/close` applies (4).
    #[must_use]
    pub fn can_close(self) -> bool {
        self == Self::Confirmed
    }

    /// `payment/reverse` applies (4, 7).
    #[must_use]
    pub fn can_reverse(self) -> bool {
        matches!(self, Self::Confirmed | Self::WaitingForSettlement)
    }

    /// `payment/refund` applies (8, or 10 when remaining balance permits subsequent partial refunds).
    #[must_use]
    pub fn can_refund(self) -> bool {
        matches!(self, Self::Settled | Self::Returned)
    }
}

impl fmt::Display for PaymentStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ten_states_round_trip() {
        for (i, status) in PaymentStatus::ALL.iter().enumerate() {
            assert_eq!(status.code() as usize, i + 1);
            assert_eq!(PaymentStatus::from_code(status.code()), Some(*status));
        }
        assert_eq!(PaymentStatus::from_code(0), None);
        assert_eq!(PaymentStatus::from_code(11), None);
        let paid: Vec<u32> = PaymentStatus::ALL
            .iter()
            .filter(|s| s.is_paid())
            .map(|s| s.code())
            .collect();
        assert_eq!(paid, [4, 7, 8]);
        assert!(
            PaymentStatus::Denied.is_failed()
                && PaymentStatus::InProgress.is_pending()
                && PaymentStatus::RefundProcessing.is_pending()
                && !PaymentStatus::RefundProcessing.is_refunded()
                && PaymentStatus::Returned.is_refunded()
        );
        assert!(
            PaymentStatus::Settled.can_refund()
                && PaymentStatus::Returned.can_refund()
                && PaymentStatus::WaitingForSettlement.can_reverse()
                && PaymentStatus::Confirmed.can_close()
        );
        assert_eq!(
            PaymentStatus::WaitingForSettlement.to_string(),
            "Waiting for settlement"
        );
    }
}
