def cbe_run
  yield
end

cbe_run { p CbeLate2.new.at(0) }

class CbeLate2
  T = [5, 6]
  def at(i) = T[i]
end
