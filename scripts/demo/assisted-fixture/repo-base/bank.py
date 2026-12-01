class InsufficientFunds(Exception):
    pass


class Bank:
    def __init__(self):
        self.balances = {}

    def open(self, name, amount=0):
        if amount < 0:
            raise ValueError("opening balance must be >= 0")
        self.balances[name] = amount

    def deposit(self, name, amount):
        if amount <= 0:
            raise ValueError("deposit must be positive")
        self.balances[name] += amount

    def withdraw(self, name, amount):
        if amount <= 0:
            raise ValueError("withdrawal must be positive")
        if self.balances[name] < amount:
            raise InsufficientFunds(name)
        self.balances[name] -= amount

    def balance(self, name):
        return self.balances[name]
