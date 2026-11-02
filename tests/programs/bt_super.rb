class BtBase
  def f(x)
    1 / x
  end
end

class BtChild < BtBase
  def f(x)
    super(x) + 1
  end
end

BtChild.new.f(0)
