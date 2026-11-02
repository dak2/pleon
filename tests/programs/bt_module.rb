module BtMixin
  def m(x)
    1 / x
  end
end

class BtHost
  include BtMixin
end

BtHost.new.m(0)
