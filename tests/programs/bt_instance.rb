class BtCell
  def initialize(n)
    @n = n
  end

  def ratio(x)
    @n / x
  end

  def twice(x)
    ratio(x) * 2
  end
end

BtCell.new(4).twice(0)
