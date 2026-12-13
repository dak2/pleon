class Money
  def initialize(cents)
    @cents = cents
  end

  def inspect
    "#<Money #{@cents}>"
  end
end

p [Money.new(1)]
