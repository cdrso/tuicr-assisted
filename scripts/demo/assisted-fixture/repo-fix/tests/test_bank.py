import pytest

from bank import Bank, InsufficientFunds


def test_withdraw_more_than_balance_fails():
    bank = Bank()
    bank.open("alice", 10)
    with pytest.raises(InsufficientFunds):
        bank.withdraw("alice", 20)


def test_transfer_moves_money():
    bank = Bank()
    bank.open("alice", 100)
    bank.open("bob", 0)
    bank.transfer("alice", "bob", 30)
    assert bank.balance("alice") == 70
    assert bank.balance("bob") == 30
