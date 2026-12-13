class BtBase
  def f(x)
    1 / x
  end
end

class BtChild < BtBase
  def f(x)
    puts "child"
    super(x)
  end
end

BtChild.new.f(0)
