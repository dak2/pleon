class Vault
  def initialize(balance)
    raise ArgumentError, "negative balance" if balance < 0
    @balance = balance
  end
end

Vault.new(1)
puts "opened"
Vault.new(-1)
