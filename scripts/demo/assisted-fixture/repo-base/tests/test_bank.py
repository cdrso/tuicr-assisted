import pytest

from bank import Bank, InsufficientFunds


def test_withdraw_more_than_balance_fails():
    bank = Bank()
    bank.open("alice", 10)
    with pytest.raises(InsufficientFunds):
        bank.withdraw("alice", 20)
