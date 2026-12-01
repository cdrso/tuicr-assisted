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

    def transfer(self, src, dst, amount, limit=None):
        if limit is not None and amount > limit:
            raise ValueError(f"transfer over the daily limit of {limit}")
        if self.balances[src] < amount:
            raise InsufficientFunds(src)
        self.balances[src] -= amount
        self.balances[dst] += amount

    def balance(self, name):
        return self.balances[name]
