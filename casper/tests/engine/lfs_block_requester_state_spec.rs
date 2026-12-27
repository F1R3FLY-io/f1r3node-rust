// See casper/src/test/scala/coop/rchain/casper/engine/LfsBlockRequesterStateSpec.scala

use std::collections::HashSet;

use casper::rust::engine::lfs_block_requester::ST;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn get_next_should_return_empty_list_when_called_again() {
        let mut st = ST::new(HashSet::from([10]), None, None);

        // Calling next should produce initial set
        let ids1 = st.get_next(false);
        assert_eq!(ids1, HashSet::from([10]));

        // Calling next again should NOT return new items
        let ids2 = st.get_next(false);
        assert_eq!(ids2, HashSet::new());
    }

    #[test]
    fn get_next_should_return_new_items_after_add() {
        let mut st = ST::new(HashSet::from([10]), None, None);
        st.add(HashSet::from([9, 8]));

        let ids = st.get_next(false);
        assert_eq!(ids, HashSet::from([10, 9, 8]));
    }

    #[test]
    fn get_next_should_return_requested_items_on_resend() {
        let mut st = ST::new(HashSet::from([10]), None, None);

        let ids1 = st.get_next(false);
        assert_eq!(ids1, HashSet::from([10]));

        // Calling next with resend should return already requested
        let ids2 = st.get_next(true);
        assert_eq!(ids2, HashSet::from([10]));
    }

    #[test]
    fn received_should_return_true_for_requested_and_false_for_unknown() {
        let mut st = ST::new(HashSet::from([10]), None, None);

        st.get_next(false);

        let receive_info = st.received(10, 100, None, true);
        assert!(receive_info.requested);

        let receive_info_unknown = st.received(100, 200, None, true);
        assert!(!receive_info_unknown.requested);
    }

    #[test]
    fn received_should_return_flag_based_on_calculated_height() {
        let mut st = ST::new(
            HashSet::from([10, 11]),
            Some(HashSet::from([10])),
            Some(200),
        );

        st.get_next(false);

        // Received the last latest item (sets minimum height)
        let receive_info1 = st.received(10, 100, None, true);
        assert!(receive_info1.requested);
        assert!(receive_info1.latest);
        assert!(receive_info1.lastlatest);

        // Minimum height should be recalculated based on the last latest item (-1)
        assert_eq!(st.lower_bound, 99);

        // Mark next as requested
        let ids2 = st.get_next(false);
        assert_eq!(ids2, HashSet::from([11]));

        // Received higher height should be accepted
        let receive_info3 = st.received(11, 50, None, true);
        assert!(receive_info3.requested);

        // Minimum height should stay the same after all latest items received
        assert_eq!(st.lower_bound, 99);
    }

    #[test]
    fn received_should_return_next_only_after_latest_are_received() {
        let mut st = ST::new(
            HashSet::from([10, 11, 12]),
            Some(HashSet::from([10, 11])),
            None,
        );

        st.get_next(false);

        // Received latest item
        let receive_info = st.received(10, 100, None, true);
        assert!(receive_info.requested);
        assert!(receive_info.latest);
        assert!(!receive_info.lastlatest);

        // Before all latest received, next should be empty
        let ids1 = st.get_next(false);
        assert_eq!(ids1, HashSet::new());

        // Received latest item (the last one)
        let receive_info1 = st.received(11, 110, None, true);
        assert!(receive_info1.requested);
        assert!(receive_info1.latest);
        assert!(receive_info1.lastlatest);

        // After the last of latest received, the rest of items should be requested
        let ids4 = st.get_next(false);
        assert_eq!(ids4, HashSet::from([12]));
    }

    #[test]
    fn done_should_make_state_finished() {
        let mut st = ST::new(HashSet::from([10]), None, None);

        // If item is not received, it should stay unfinished
        st.done(10);
        assert!(!st.is_finished());

        st.get_next(false);
        st.received(10, 100, None, true);

        st.done(10);
        assert!(st.is_finished());
    }

    #[test]
    fn from_start_to_finish_should_receive_one_item() {
        let mut st = ST::new(HashSet::from([10]), Some(HashSet::from([10])), None);

        let ids1 = st.get_next(false);
        assert_eq!(ids1, HashSet::from([10]));

        let ids2 = st.get_next(false);
        assert_eq!(ids2, HashSet::new());

        // It should not be finished until all items are Done
        assert!(!st.is_finished());

        let receive_info = st.received(10, 100, None, true);
        assert!(receive_info.requested);

        st.done(10);

        // Return finished when all items as Done
        assert!(st.is_finished());
    }
}
