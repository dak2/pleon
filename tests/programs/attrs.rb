class Account
  attr_reader :owner
  attr_accessor :balance
  attr_writer :note

  def initialize(owner)
    @owner = owner
    @balance = 0
    @note = ""
    @locked = false
  end

  def deposit(amount)
    self.balance = balance + amount
    lock if balance > 100
    balance
  end

  def summary
    "#{owner}: #{balance} #{@note}"
  end

  private

  attr_reader :locked

  def lock
    @locked = true
  end
end

a = Account.new("ann")
a.deposit(40)
puts a.deposit(70)
a.balance = a.balance - 5
a.note = "ok"
puts a.summary
puts(a.balance = 7)
puts a.balance
